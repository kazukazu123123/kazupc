use kazupc::MAX_DISKS;

pub const BAR_HEIGHT: u32 = 24;
pub const ROW_HEIGHT: u32 = 22;
pub const PANEL_WIDTH: u32 = 260;
pub const PANEL_HEIGHT: u32 = (MAX_DISKS as u32 + 1) * ROW_HEIGHT;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Page {
    Machine,
    Disk,
    Disks,
    Drive(usize),
    #[cfg(windows)]
    Help,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    Open(Page),
    Machine(&'static str),
    CreateDisk,
    InsertDisk(usize),
    EjectDisk(usize),
}

impl Page {
    pub fn root(self) -> Self {
        match self {
            Self::Disks | Self::Drive(_) => Self::Disk,
            page => page,
        }
    }

    pub fn parent(self) -> Option<Self> {
        match self {
            Self::Drive(_) => Some(Self::Disks),
            Self::Disks => Some(Self::Disk),
            _ => None,
        }
    }
}

pub const TABS: &[(Page, &str, u32)] = &[
    (Page::Machine, "Machine", 76),
    (Page::Disk, "Disk", 50),
    #[cfg(windows)]
    (Page::Help, "Help", 51),
];

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Row {
    pub label: String,
    pub action: Option<Action>,
}

impl Row {
    fn new(label: impl Into<String>, action: Action) -> Self {
        Self {
            label: label.into(),
            action: Some(action),
        }
    }

    fn disabled(label: impl Into<String>) -> Self {
        Self {
            label: label.into(),
            action: None,
        }
    }
}

pub fn rows(page: Page, running: bool, status: impl FnOnce(usize) -> (String, bool)) -> Vec<Row> {
    match page {
        Page::Machine => {
            let mut items = vec![
                Row::new(
                    if running { "Pause" } else { "Resume" },
                    Action::Machine("machine.running"),
                ),
                Row::new("CPU Speed per Hart...", Action::Machine("machine.speed")),
            ];
            #[cfg(windows)]
            items.push(Row::new(
                "CPU State...",
                Action::Machine("machine.cpu_state"),
            ));
            items.extend([
                Row::new("Reset...", Action::Machine("machine.reset")),
                Row::new("Exit...", Action::Machine("machine.exit")),
            ]);
            items
        }
        Page::Disk => vec![
            Row::new("Create Disk...", Action::CreateDisk),
            Row::new("Manage Disks >", Action::Open(Page::Disks)),
        ],
        Page::Disks => {
            std::iter::once(Row::new("< Back", Action::Open(Page::Disk)))
                .chain((0..MAX_DISKS).map(|slot| {
                    Row::new(format!("Disk {slot} >"), Action::Open(Page::Drive(slot)))
                }))
                .collect()
        }
        Page::Drive(slot) => {
            let (label, connected) = status(slot);
            vec![
                Row::new("< Back", Action::Open(Page::Disks)),
                Row::disabled(label),
                Row::new("Insert...", Action::InsertDisk(slot)),
                if connected {
                    Row::new("Eject", Action::EjectDisk(slot))
                } else {
                    Row::disabled("Eject")
                },
            ]
        }
        #[cfg(windows)]
        Page::Help => vec![Row::new(
            "Third-party Licenses...",
            Action::Machine("help.licenses"),
        )],
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Menu {
    pub page: Option<Page>,
    pub rows: Vec<Row>,
    pub selected: Option<usize>,
}

impl Menu {
    pub fn open(&mut self, page: Page, rows: Vec<Row>, keyboard: bool) {
        self.page = Some(page);
        self.rows = rows;
        self.selected = None;
        if keyboard {
            self.move_selection(1);
        }
    }

    pub fn select(&mut self, row: Option<usize>) {
        self.selected =
            row.filter(|&index| self.rows.get(index).is_some_and(|row| row.action.is_some()));
    }

    pub fn move_selection(&mut self, direction: isize) {
        let len = self.rows.len() as isize;
        let start = self
            .selected
            .map_or(if direction > 0 { -1 } else { 0 }, |i| i as isize);
        for step in 1..=len {
            let index = (start + direction * step).rem_euclid(len) as usize;
            if self.rows[index].action.is_some() {
                self.selected = Some(index);
                return;
            }
        }
    }

    pub fn action(&self) -> Option<Action> {
        self.selected.and_then(|index| self.rows.get(index)?.action)
    }
}

#[derive(Clone, Copy)]
pub struct Layout {
    pub width: u32,
    pub scale: u32,
}

impl Layout {
    pub fn tabs(self) -> impl Iterator<Item = (Page, &'static str, u32, u32)> {
        TABS.iter().scan(0, move |x, &(page, label, width)| {
            let start = *x;
            *x += width * self.scale;
            Some((page, label, start, *x))
        })
    }

    pub fn tab_at(self, x: f64, y: f64) -> Option<Page> {
        if y < 0.0 || y >= f64::from(BAR_HEIGHT * self.scale) {
            return None;
        }
        self.tabs()
            .find(|&(_, _, left, right)| (f64::from(left)..f64::from(right)).contains(&x))
            .map(|(page, _, _, _)| page)
    }

    pub fn panel(self, page: Page) -> (u32, u32) {
        let width = (PANEL_WIDTH * self.scale).min(self.width);
        let left = self
            .tabs()
            .find_map(|(tab, _, left, _)| (tab == page.root()).then_some(left))
            .unwrap_or(0);
        (left.min(self.width - width), width)
    }

    pub fn row_at(self, page: Page, count: usize, x: f64, y: f64) -> Option<usize> {
        let (left, width) = self.panel(page);
        let top = f64::from(BAR_HEIGHT * self.scale);
        if !(f64::from(left)..f64::from(left + width)).contains(&x) || y < top {
            return None;
        }
        let row = ((y - top) / f64::from(ROW_HEIGHT * self.scale)) as usize;
        (row < count).then_some(row)
    }
}
