//! A small egui/eframe debugger front-end for kazucpu.
//!
//! Shows integer and floating-point registers, PC, a live disassembly around
//! the current instruction, and the program's console output. Supports single
//! stepping, free running (with an adjustable speed), and reset.
//!
//! Usage: cargo run --bin gui -- program.elf

use eframe::egui;
use kazucpu::cpu::{Cpu, RETURN_MAGIC};
use kazucpu::disasm;
use kazucpu::elf;
use kazucpu::memory::Memory;

const MEM_SIZE: usize = 16 * 1024 * 1024;
const STACK_TOP: u32 = (MEM_SIZE as u32 - 16) & !0xf;

/// Build a fresh CPU from ELF bytes, wired up like the CLI (capture output).
fn load_cpu(bytes: &[u8]) -> (Cpu, u32) {
    let mut mem = Memory::new(MEM_SIZE);
    let loaded = elf::load(bytes, &mut mem).expect("failed to parse ELF");
    let mut cpu = Cpu::new(mem, loaded.entry);
    cpu.capture = true;
    cpu.write_reg(2, STACK_TOP); // sp
    cpu.write_reg(1, RETURN_MAGIC); // ra sentinel
    (cpu, loaded.entry)
}

struct App {
    cpu: Cpu,
    elf_bytes: Vec<u8>,
    entry: u32,
    path: String,
    running: bool,
    halted: Option<i32>,
    steps_per_frame: usize,
    executed: u64,
}

impl App {
    fn new(elf_bytes: Vec<u8>, path: String) -> Self {
        let (cpu, entry) = load_cpu(&elf_bytes);
        App {
            cpu,
            elf_bytes,
            entry,
            path,
            running: false,
            halted: None,
            steps_per_frame: 2000,
            executed: 0,
        }
    }

    fn reset(&mut self) {
        let (cpu, entry) = load_cpu(&self.elf_bytes);
        self.cpu = cpu;
        self.entry = entry;
        self.running = false;
        self.halted = None;
        self.executed = 0;
    }

    /// Execute a single instruction, tracking halt state.
    fn single_step(&mut self) {
        if self.halted.is_some() {
            return;
        }
        if let Some(code) = self.cpu.step_once() {
            self.halted = Some(code);
            self.running = false;
        }
        self.executed += 1;
    }
}

impl eframe::App for App {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        // While running, execute a batch of instructions per frame.
        if self.running && self.halted.is_none() {
            for _ in 0..self.steps_per_frame {
                if let Some(code) = self.cpu.step_once() {
                    self.halted = Some(code);
                    self.running = false;
                    break;
                }
                self.executed += 1;
            }
            ui.ctx().request_repaint(); // keep animating
        }

        // --- Top: controls ---
        egui::Panel::top("controls").show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.heading("kazucpu");
                ui.separator();
                if ui.button("Step").clicked() {
                    self.single_step();
                }
                let run_label = if self.running { "Pause" } else { "Run" };
                if ui.add_enabled(self.halted.is_none(), egui::Button::new(run_label)).clicked() {
                    self.running = !self.running;
                }
                if ui.button("Reset").clicked() {
                    self.reset();
                }
                ui.separator();
                ui.add(egui::Slider::new(&mut self.steps_per_frame, 1..=200_000).logarithmic(true).text("steps/frame"));
            });
            ui.horizontal(|ui| {
                ui.monospace(format!("pc = {:#010x}", self.cpu.pc));
                ui.separator();
                ui.monospace(format!("executed = {}", self.executed));
                ui.separator();
                match self.halted {
                    Some(code) => ui.colored_label(egui::Color32::LIGHT_RED, format!("halted (exit {code})")),
                    None if self.running => ui.colored_label(egui::Color32::LIGHT_GREEN, "running"),
                    None => ui.colored_label(egui::Color32::GRAY, "paused"),
                };
            });
        });

        // --- Bottom: console output ---
        egui::Panel::bottom("console")
            .resizable(true)
            .default_size(160.0)
            .show(ui, |ui| {
                ui.label(format!("console  ({})", self.path));
                let mut text = self.cpu.out.clone();
                let available = ui.available_size();
                ui.allocate_ui_with_layout(
                    available,
                    egui::Layout::top_down(egui::Align::LEFT),
                    |ui| {
                        egui::ScrollArea::vertical()
                            .stick_to_bottom(true)
                            .auto_shrink([false; 2])
                            .show(ui, |ui| {
                                ui.add(
                                    egui::TextEdit::multiline(&mut text)
                                        .font(egui::TextStyle::Monospace)
                                        .desired_width(f32::INFINITY)
                                        .interactive(false),
                                );
                            });
                    },
                );
            });

        // --- Left: registers ---
        egui::Panel::left("registers").default_size(300.0).show(ui, |ui| {
            egui::ScrollArea::vertical().show(ui, |ui| {
                ui.strong("Integer registers");
                egui::Grid::new("int_regs").num_columns(3).striped(true).show(ui, |ui| {
                    for i in 0..32u32 {
                        let v = self.cpu.read_reg(i);
                        ui.monospace(format!("x{i}"));
                        ui.monospace(disasm::reg_name(i));
                        ui.monospace(format!("{v:#010x}"));
                        ui.end_row();
                    }
                });
                ui.separator();
                ui.strong("Float registers (as f64)");
                egui::Grid::new("float_regs").num_columns(2).striped(true).show(ui, |ui| {
                    for i in 0..32u32 {
                        ui.monospace(format!("f{i}"));
                        ui.monospace(format!("{}", self.cpu.read_f64(i)));
                        ui.end_row();
                    }
                });
            });
        });

        // --- Center: disassembly around pc ---
        egui::CentralPanel::default().show(ui, |ui| {
            ui.strong("Disassembly");
            egui::ScrollArea::vertical().show(ui, |ui| {
                let mut addr = self.cpu.pc;
                for _ in 0..40 {
                    if addr == RETURN_MAGIC {
                        ui.monospace(format!("{addr:#010x}:  <end of program>"));
                        break;
                    }
                    let (word, len) = self.cpu.fetch(addr);
                    let text = format!("{addr:#010x}:  {}", disasm::disasm(word, addr));
                    if addr == self.cpu.pc {
                        ui.colored_label(egui::Color32::YELLOW, egui::RichText::new(format!("▶ {text}")).monospace());
                    } else {
                        ui.monospace(format!("  {text}"));
                    }
                    addr = addr.wrapping_add(len);
                }
            });
        });
    }
}

fn main() -> eframe::Result<()> {
    let args: Vec<String> = std::env::args().collect();
    let path = match args.iter().skip(1).find(|a| !a.starts_with("--")) {
        Some(p) => p.clone(),
        None => {
            eprintln!("usage: {} <program.elf>", args.first().map(String::as_str).unwrap_or("gui"));
            std::process::exit(2);
        }
    };
    let bytes = std::fs::read(&path).expect("cannot read ELF file");

    let native_options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default().with_inner_size([1100.0, 720.0]),
        ..Default::default()
    };
    eframe::run_native(
        "kazucpu debugger",
        native_options,
        Box::new(move |_cc| Ok(Box::new(App::new(bytes, path)))),
    )
}
