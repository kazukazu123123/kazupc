#[derive(Clone, Copy, Debug)]
pub struct Animation {
    from: u32,
    target: u32,
    start: u64,
}
impl Animation {
    pub const DURATION: u64 = 240_000;
    pub const fn new() -> Self {
        Self {
            from: 0,
            target: 0,
            start: 0,
        }
    }
    pub fn value(&self, now: u64) -> u32 {
        let t = now.saturating_sub(self.start).min(Self::DURATION) * 1024 / Self::DURATION;
        let ease = t * t * (3072 - 2 * t) / 1048576;
        (i64::from(self.from)
            + (i64::from(self.target) - i64::from(self.from)) * ease as i64 / 1024) as u32
    }
    pub fn set(&mut self, open: bool, now: u64) {
        let target = if open { 1024 } else { 0 };
        if target != self.target {
            self.from = self.value(now);
            self.target = target;
            self.start = now;
        }
    }
    pub fn active(&self, now: u64) -> bool {
        self.from != self.target && now.saturating_sub(self.start) < Self::DURATION
    }
    pub fn reset(&mut self) {
        *self = Self::new();
    }
}
