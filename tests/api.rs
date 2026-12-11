use kazupc::{KazuPC, MemAttrs, MemOps, MemResult, State, StopReason};
use std::{cell::RefCell, rc::Rc, sync::Arc};

#[derive(Debug)]
struct Device;

impl MemOps for Device {
    fn read(&self, _: u64, dst: &mut [u8], _: MemAttrs) -> MemResult {
        dst.fill(42);
        Ok(())
    }

    fn write(&self, _: u64, _: &[u8], _: MemAttrs) -> MemResult {
        Ok(())
    }
}

#[test]
fn lifecycle_and_memory() {
    let mut k = KazuPC::default();
    let events = Rc::new(RefCell::new(Vec::new()));
    let e = events.clone();
    k.on_stopped(move |event| {
        e.borrow_mut()
            .push(matches!(event.reason, StopReason::Requested))
    });
    k.load_program(&[0x0000006f]).unwrap();
    assert_eq!(k.read_memory(0, 4).unwrap(), [0x6f, 0, 0, 0]);
    k.start();
    k.tick(2);
    k.pause();
    assert_eq!(k.state(), State::Paused);
    k.tick(2);
    k.resume();
    k.stop();
    assert_eq!(*events.borrow(), vec![true]);
    k.reset();
    assert_eq!(k.read_memory(0, 4).unwrap(), [0x6f, 0, 0, 0]);
    k.run_for(3);
    assert_eq!(*events.borrow(), vec![true, false]);
    k.add_device("test", 0x20000000, 1, Arc::new(Device))
        .unwrap();
    assert_eq!(k.read_memory(0x20000000, 1).unwrap(), [42]);
    k.set_speed(1000000);
    assert_eq!(k.speed(), 1000000);
}

#[test]
fn configurable_ram() {
    use kazupc::KazuPCConfig;
    let size = 128 * 1024 * 1024;
    let k = KazuPC::new(KazuPCConfig {
        ram_size: size,
        ..Default::default()
    })
    .unwrap();
    assert_eq!(k.ram_size(), size);
    k.write_memory(size - 1, &[42]).unwrap();
    assert_eq!(k.read_memory(size - 1, 1).unwrap(), [42]);
    assert!(k.read_memory(size, 1).is_err());
    assert!(
        KazuPC::new(KazuPCConfig {
            ram_size: 0,
            ..Default::default()
        })
        .is_err()
    );
    assert!(
        KazuPC::new(KazuPCConfig {
            ram_size: 512 * 1024 * 1024,
            ..Default::default()
        })
        .is_err()
    );
}

#[test]
fn displays() {
    use kazupc::DisplayConfig;
    let mut k = KazuPC::default();
    let c = DisplayConfig {
        width: 2,
        height: 2,
        vram_addr: 0x20000000,
        refresh_rate: 60,
    };
    let a = k.add_display(c).unwrap();
    let b = k
        .add_display(DisplayConfig {
            vram_addr: 0x30000000,
            ..c
        })
        .unwrap();
    assert_eq!((a, b), (0, 1));
    let old = k.get_display(a).unwrap().generation;
    k.write_memory(c.vram_addr, &[1, 2, 3, 0]).unwrap();
    assert_eq!(&k.capture_frame(a).unwrap().pixels[..4], &[1, 2, 3, 0]);
    let frames = Rc::new(RefCell::new(Vec::new()));
    let f = frames.clone();
    k.on_frame(move |frame| f.borrow_mut().push(frame.display_id));
    k.poll_displays().unwrap();
    assert_eq!(*frames.borrow(), vec![0, 1]);
    k.remove_display(a).unwrap();
    assert!(k.read_memory(c.vram_addr, 1).is_err());
    assert_eq!(k.add_display(c).unwrap(), a);
    assert_ne!(k.get_display(a).unwrap().generation, old);
    assert_eq!(
        k.list_displays().iter().map(|d| d.id).collect::<Vec<_>>(),
        vec![0, 1]
    );
}
