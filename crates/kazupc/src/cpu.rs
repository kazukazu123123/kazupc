use rsemu_core::exec::{Exit, ExitMask, ExitingCore};
use rsemu_core::space::AddressSpace;
use rsemu_cpu_riscv::{Config, Hart};
use std::sync::Arc;

pub struct Cpu {
    hart: Hart,
}

pub struct RunResult {
    pub steps: usize,
    pub cycles: u64,
    pub exit: Option<Exit>,
}

impl Cpu {
    pub fn new(space: Arc<AddressSpace>, reset_vector: u64) -> Self {
        Self::with_id(space, reset_vector, 0)
    }
    pub fn with_id(space: Arc<AddressSpace>, reset_vector: u64, id: u64) -> Self {
        let hart = Hart::new(
            Config::rv64gc()
                .with_reset_vector(reset_vector)
                .with_hartid(id),
        );
        hart.attach_space(space);
        hart.set_exit_mask(ExitMask::from_bits(u32::MAX));
        Self { hart }
    }

    pub fn is_waiting(&self) -> bool {
        self.hart.is_waiting()
    }
    pub fn set_interrupt(&self, mask: u64, asserted: bool) {
        self.hart.set_interrupt(mask, asserted);
    }
    pub fn run(&self, max_steps: usize) -> RunResult {
        let mut cycles = 0u64;
        for step in 0..max_steps {
            let (used, exit) = self.hart.step_to_exit();
            cycles = cycles.saturating_add(used);
            if exit.is_some() || self.hart.is_waiting() {
                return RunResult {
                    steps: step + 1,
                    cycles,
                    exit,
                };
            }
        }
        RunResult {
            steps: max_steps,
            cycles,
            exit: None,
        }
    }
}
