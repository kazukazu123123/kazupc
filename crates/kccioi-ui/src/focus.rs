#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Focus {
    current: usize,
}

impl Focus {
    pub const fn new(current: usize) -> Self {
        Self { current }
    }

    pub fn current(self) -> usize {
        self.current
    }

    pub fn set(&mut self, id: usize) {
        self.current = id;
    }

    pub fn advance(&mut self, order: &[usize], reverse: bool) {
        if order.is_empty() {
            return;
        }
        self.current = match order.iter().position(|&id| id == self.current) {
            Some(i) => {
                order[if reverse {
                    (i + order.len() - 1) % order.len()
                } else {
                    (i + 1) % order.len()
                }]
            }
            None => order[if reverse { order.len() - 1 } else { 0 }],
        };
    }
}
