#[derive(Clone, Copy, Debug)]
pub struct Animation {
    from: u32,
    target: u32,
    start: u64,
}

impl Default for Animation {
    fn default() -> Self {
        Self::new()
    }
}

impl Animation {
    pub const DURATION: u64 = 120_000;

    pub const fn new() -> Self {
        Self {
            from: 0,
            target: 0,
            start: 0,
        }
    }

    pub fn value(&self, now: u64) -> u32 {
        let t = (now.saturating_sub(self.start).min(Self::DURATION) * 1024 / Self::DURATION) as u32;
        // Ease-out exponential: 1 - 2^(-10t), table every 1/32
        // with linear interpolation between entries.
        const EASE: [u32; 33] = [
            0, 199, 360, 489, 593, 677, 745, 799, 843, 878, 907, 929, 948, 963, 975, 984, 992, 998,
            1003, 1007, 1011, 1013, 1015, 1017, 1018, 1019, 1020, 1021, 1022, 1022, 1022, 1023,
            1024,
        ];
        let i = (t / 32) as usize;
        let ease = if i >= 32 {
            1024
        } else {
            EASE[i] + (EASE[i + 1] - EASE[i]) * (t % 32) / 32
        };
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
