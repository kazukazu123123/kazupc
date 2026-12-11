use core::{
    arch::asm,
    fmt::{self, Write},
};
use kazupc_hal::device_map::{CLASS_KEYBOARD, CLASS_TIMER};
use kccioi_ui::{Cursor, Input, Rect, Ui, theme, widgets::Button};

const SAMPLE_US: u64 = 5_000_000;
const ESCAPE: usize = 41;
const ITERATIONS: u64 = 4096;
const BATCH_INSTRUCTIONS: u64 = ITERATIONS * 4;
pub const MIN_WIDTH: i32 = 320;
pub const MIN_HEIGHT: i32 = 156;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Workload {
    Integer,
    Load,
    Store,
}

impl Workload {
    const ALL: [Self; 3] = [Self::Integer, Self::Load, Self::Store];

    fn label(self) -> &'static str {
        match self {
            Self::Integer => "Integer",
            Self::Load => "RAM load",
            Self::Store => "RAM store",
        }
    }

    fn run_batch(self, word: &mut u64) {
        // Each iteration executes exactly four guest instructions, including
        // the loop update and branch. The RAM operand is an aligned, live
        // stack word and the assembly accesses only that word.
        unsafe {
            match self {
                Self::Integer => asm!(
                    "2:",
                    "addi {value}, {value}, 3",
                    "xor {value}, {value}, {left}",
                    "addi {left}, {left}, -1",
                    "bnez {left}, 2b",
                    value = inout(reg) 1u64 => _,
                    left = inout(reg) ITERATIONS => _,
                    options(nostack, nomem),
                ),
                Self::Load => asm!(
                    "2:",
                    "ld {loaded}, 0({address})",
                    "xor {value}, {value}, {loaded}",
                    "addi {left}, {left}, -1",
                    "bnez {left}, 2b",
                    address = in(reg) word as *mut u64,
                    loaded = out(reg) _,
                    value = inout(reg) 1u64 => _,
                    left = inout(reg) ITERATIONS => _,
                    options(nostack, readonly),
                ),
                Self::Store => asm!(
                    "2:",
                    "sd {value}, 0({address})",
                    "addi {value}, {value}, 3",
                    "addi {left}, {left}, -1",
                    "bnez {left}, 2b",
                    address = in(reg) word as *mut u64,
                    value = inout(reg) 1u64 => _,
                    left = inout(reg) ITERATIONS => _,
                    options(nostack),
                ),
            }
        }
    }

    fn measure(self, timer: usize, escape_word: Option<usize>) -> Option<Sample> {
        // Timer and keyboard BARs stay mapped for this Setup session.
        // Timer offset zero is an aligned read-only microsecond register.
        let now = || unsafe { (timer as *const u64).read_volatile() };
        let mut word = 0x1234_5678_9abc_def0;
        let mut instructions = 0;
        let start = now();
        loop {
            self.run_batch(&mut word);
            instructions += BATCH_INSTRUCTIONS;
            let elapsed_us = now().saturating_sub(start);
            if escape_word
                .is_some_and(|address| kazupc_hal::read(address) & (1 << (ESCAPE % 32)) != 0)
            {
                return None;
            }
            if elapsed_us >= SAMPLE_US {
                return Some(Sample {
                    instructions,
                    elapsed_us,
                });
            }
        }
    }
}

#[derive(Clone, Copy)]
struct Sample {
    instructions: u64,
    elapsed_us: u64,
}

struct Text {
    bytes: [u8; 64],
    len: usize,
}

impl Text {
    fn new() -> Self {
        Self {
            bytes: [0; 64],
            len: 0,
        }
    }

    fn as_str(&self) -> &str {
        core::str::from_utf8(&self.bytes[..self.len]).unwrap_or("")
    }
}

impl Write for Text {
    fn write_str(&mut self, text: &str) -> fmt::Result {
        let end = self.len + text.len();
        self.bytes
            .get_mut(self.len..end)
            .ok_or(fmt::Error)?
            .copy_from_slice(text.as_bytes());
        self.len = end;
        Ok(())
    }
}

fn draw(ui: &Ui, samples: &[Option<Sample>], running: Option<Workload>) -> i32 {
    let w = ui.display.width;
    let h = ui.display.height;
    let compact = h < 222;
    let (row_top, row_step) = if compact { (38, 25) } else { (84, 32) };
    ui.rect(0, 0, w, h, theme::BACKGROUND);
    ui.rect(0, 0, w, if compact { 30 } else { 42 }, 0xff333333);
    ui.text_fit(
        20,
        if compact { 7 } else { 13 },
        "Test bench",
        theme::WHITE,
        w - 40,
    );
    if !compact {
        ui.text_fit(20, 56, "Hart 0 wall-clock throughput", theme::TEXT, w - 40);
    }
    let value_x = (w / 3).max(112);
    for (i, (workload, sample)) in Workload::ALL.into_iter().zip(samples).enumerate() {
        let y = row_top + i as i32 * row_step;
        let text_y = y + (row_step - 18) / 2;
        ui.rect(20, y, w - 40, row_step - 2, theme::PANEL);
        ui.text_fit(28, text_y, workload.label(), theme::TEXT, value_x - 36);
        let mut text = Text::new();
        let value = match sample {
            Some(sample) => {
                // Instructions per microsecond is already in MIPS.
                let mips = (sample.instructions * 100 + sample.elapsed_us / 2) / sample.elapsed_us;
                let _ = write!(
                    text,
                    "{}.{:02} MIPS   {} ms",
                    mips / 100,
                    mips % 100,
                    sample.elapsed_us / 1000,
                );
                text.as_str()
            }
            None if running == Some(workload) => "Running...",
            None => "-",
        };
        ui.text_fit(value_x, text_y, value, theme::TEXT, w - value_x - 28);
    }
    row_top + Workload::ALL.len() as i32 * row_step + 12
}

pub fn show(ui: &Ui) {
    ui.set_clip(None);
    ui.set_offset_y(0);

    let Some(timer) = kazupc_hal::find(CLASS_TIMER) else {
        return;
    };
    let escape_word = kazupc_hal::find(CLASS_KEYBOARD).map(|base| base + 4 * (ESCAPE / 32));
    let mut samples = [None; Workload::ALL.len()];
    for (i, workload) in Workload::ALL.into_iter().enumerate() {
        let footer_y = draw(ui, &samples, Some(workload));
        ui.text_fit(
            20,
            footer_y - 4,
            "Esc: Cancel",
            theme::TEXT,
            ui.display.width - 40,
        );
        kazupc_hal::present();
        let Some(sample) = workload.measure(timer, escape_word) else {
            return;
        };
        samples[i] = Some(sample);
    }

    let footer_y = draw(ui, &samples, None);
    let back = Button {
        bounds: Rect::new(20, footer_y, 112, 30),
        label: "Back",
    };
    let mut input = Input::new();
    let mut cursor = Cursor::new();
    let mut last_hover = None;
    loop {
        let hovered = back.bounds.contains(input.x, input.y);
        cursor.show(ui, input.x, input.y, hovered);
        if last_hover != Some(hovered) {
            back.draw(ui, hovered, true);
            kazupc_hal::present();
            last_hover = Some(hovered);
        }
        let event = input.wait();
        if event.key == ESCAPE || back.activated(&event, input.x, input.y, true) {
            cursor.hide(ui);
            return;
        }
    }
}
