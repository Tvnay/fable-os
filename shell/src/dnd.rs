//! Files dragged between windows. Slint knows drags only inside one window, so a program that gives or takes files listens
//! here, beside what its toolkit does.
use crate::ops::{decode, encode};
use std::{
    fs::File,
    io::{Read, Write},
    os::fd::{AsFd, FromRawFd},
    path::PathBuf,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
};
use wayland_client::{
    Connection, Dispatch, EventQueue, Proxy, QueueHandle, WEnum, delegate_noop, event_created_child,
    globals::{GlobalListContents, registry_queue_init},
    protocol::{
        wl_buffer::WlBuffer,
        wl_compositor::WlCompositor,
        wl_data_device::{self, WlDataDevice},
        wl_data_device_manager::{DndAction, WlDataDeviceManager},
        wl_data_offer::{self, WlDataOffer},
        wl_data_source::{self, WlDataSource},
        wl_pointer::{self, WlPointer},
        wl_registry::{self, WlRegistry},
        wl_seat::{self, WlSeat},
        wl_shm::{self, WlShm},
        wl_shm_pool::WlShmPool,
        wl_surface::WlSurface,
    },
};

const LIST: &str = "text/uri-list";

pub enum Drag {
    /// Files are over a window: where in it, and whether they would be copied. The answer is `Dnd::take`.
    Over(WlSurface, (f32, f32), bool),
    Gone,
    Drop(WlSurface, (f32, f32), bool, Vec<PathBuf>),
}

#[derive(Default)]
struct Now {
    /// Number of the last press of a mouse button. Only somebody who holds one may start a drag.
    press: u32,
    enter: u32,
    offer: Option<WlDataOffer>,
    over: Option<(WlSurface, (f32, f32))>,
    /// What the window manager settled on; None while files can neither be copied nor moved.
    copy: Option<bool>,
    taken: Option<bool>,
}

pub struct Dnd {
    conn: Connection,
    qh: QueueHandle<Ear>,
    compositor: WlCompositor,
    shm: WlShm,
    manager: WlDataDeviceManager,
    device: WlDataDevice,
    now: Arc<Mutex<Now>>,
}

struct Ear {
    now: Arc<Mutex<Now>>,
    tell: Arc<dyn Fn(Drag) + Send + Sync>,
    mouse: bool,
}

pub struct Ears(EventQueue<Ear>, Ear);

impl Ears {
    /// Takes what the program's own loop has read from the connection.
    pub fn hear(&mut self) {
        let _ = self.0.dispatch_pending(&mut self.1);
    }

    /// Reads the connection on a thread. Never one that a loop reads too: that loop would sleep through what the thread took.
    pub fn listen(mut self) {
        std::thread::spawn(move || while self.0.blocking_dispatch(&mut self.1).is_ok() {});
    }
}

/// What a drag of ours carries, and its picture.
struct Load(String, Option<(WlSurface, WlBuffer)>);

impl Dnd {
    /// `tell` may run on another thread. None without a window manager that knows drags.
    pub fn new(conn: Connection, tell: impl Fn(Drag) + Send + Sync + 'static) -> Option<(Self, Ears)> {
        let (globals, queue) = registry_queue_init::<Ear>(&conn).ok()?;
        let qh = queue.handle();
        let seat: WlSeat = globals.bind(&qh, 1..=5, ()).ok()?;
        let manager: WlDataDeviceManager = globals.bind(&qh, 3..=3, ()).ok()?;
        let d = Dnd {
            compositor: globals.bind(&qh, 1..=4, ()).ok()?,
            shm: globals.bind(&qh, 1..=1, ()).ok()?,
            device: manager.get_data_device(&seat, &qh, ()),
            now: Default::default(),
            manager,
            conn,
            qh,
        };
        let ear = Ear { now: d.now.clone(), tell: Arc::new(tell), mouse: false };
        Some((d, Ears(queue, ear)))
    }

    /// Whether the files may be dropped where they are now.
    pub fn take(&self, yes: bool) {
        let mut now = self.now.lock().unwrap();
        if now.taken != Some(yes) && let Some(o) = &now.offer {
            o.accept(now.enter, yes.then(|| LIST.into()));
            now.taken = Some(yes);
            let _ = self.conn.flush();
        }
    }

    /// Hands files to the window the mouse goes to. The picture is a square of so many pixels, in the byte order Wayland wants.
    pub fn start(&self, from: &WlSurface, files: &[PathBuf], picture: Option<(i32, Vec<u8>)>) {
        let text = files.iter().map(|p| format!("file://{}\r\n", encode(p))).collect();
        let picture = picture.and_then(|(side, px)| self.picture(side, &px));
        let source = self.manager.create_data_source(&self.qh, Load(text, picture.clone()));
        source.offer(LIST.into());
        source.set_actions(DndAction::Copy | DndAction::Move);
        self.device.start_drag(Some(&source), from, picture.as_ref().map(|p| &p.0), self.now.lock().unwrap().press);
        if let Some((s, b)) = picture {
            s.attach(Some(&b), 0, 0);
            s.damage(0, 0, i32::MAX, i32::MAX);
            s.commit();
        }
        let _ = self.conn.flush();
    }

    fn picture(&self, side: i32, px: &[u8]) -> Option<(WlSurface, WlBuffer)> {
        let fd = unsafe { libc::memfd_create(c"drag".as_ptr(), libc::MFD_CLOEXEC) };
        if fd < 0 || px.len() != (side * side * 4) as usize {
            return None;
        }
        let mut f = unsafe { File::from_raw_fd(fd) };
        f.write_all(px).ok()?;
        let pool = self.shm.create_pool(f.as_fd(), px.len() as i32, &self.qh, ());
        let b = pool.create_buffer(0, side, side, side * 4, wl_shm::Format::Argb8888, &self.qh, ());
        pool.destroy();
        Some((self.compositor.create_surface(&self.qh, ()), b))
    }
}

/// The files of a list that are on this computer.
pub fn files(list: &str) -> Vec<PathBuf> {
    list.lines().filter_map(|l| l.trim_end().strip_prefix("file://")).filter_map(|u| Some(decode(&u[u.find('/')?..]))).collect()
}

impl Dispatch<WlDataDevice, ()> for Ear {
    event_created_child!(Ear, WlDataDevice, [wl_data_device::EVT_DATA_OFFER_OPCODE => (WlDataOffer, AtomicBool::new(false))]);

    fn event(ear: &mut Self, _: &WlDataDevice, event: wl_data_device::Event, _: &(), conn: &Connection, _: &QueueHandle<Self>) {
        use wl_data_device::Event;
        let mut now = ear.now.lock().unwrap();
        match event {
            Event::Enter { serial, surface, x, y, id } => {
                let list = id.filter(|o| o.data::<AtomicBool>().is_some_and(|l| l.load(Ordering::Relaxed)) || { o.destroy(); false });
                *now = Now { press: now.press, enter: serial, offer: list, over: Some((surface, (x as f32, y as f32))), ..Default::default() };
            }
            Event::Motion { x, y, .. } => now.over.iter_mut().for_each(|o| o.1 = (x as f32, y as f32)),
            Event::Leave => {
                let Some(o) = now.offer.take() else { return };
                o.destroy();
                drop(now);
                return (ear.tell)(Drag::Gone);
            }
            Event::Drop => {
                let Some(o) = now.offer.take() else { return };
                let ready = now.over.take().zip(now.copy).filter(|_| now.taken == Some(true)).zip(std::io::pipe().ok());
                drop(now);
                let Some((((surface, at), copy), (read, write))) = ready else {
                    o.destroy();
                    return (ear.tell)(Drag::Gone);
                };
                o.receive(LIST.into(), write.as_fd());
                let _ = conn.flush();
                drop(write);
                // The files may come from this very program, which has to go on listening.
                let (tell, conn) = (ear.tell.clone(), conn.clone());
                std::thread::spawn(move || {
                    let mut text = String::new();
                    let _ = read.take(1 << 24).read_to_string(&mut text);
                    o.finish();
                    o.destroy();
                    let _ = conn.flush();
                    tell(Drag::Drop(surface, at, copy, files(&text)));
                });
                return;
            }
            // The clipboard is somebody else's work.
            Event::Selection { id: Some(o) } => return o.destroy(),
            _ => return,
        }
        let (Some(o), Some((surface, at))) = (&now.offer, now.over.clone()) else { return };
        // Asked again at every step, because the answer changes with the Ctrl key.
        o.set_actions(DndAction::Copy | DndAction::Move, DndAction::Move);
        let copy = now.copy == Some(true);
        drop(now);
        (ear.tell)(Drag::Over(surface, at, copy));
    }
}
impl Dispatch<WlDataOffer, AtomicBool> for Ear {
    fn event(ear: &mut Self, _: &WlDataOffer, event: wl_data_offer::Event, list: &AtomicBool, _: &Connection, _: &QueueHandle<Self>) {
        match event {
            wl_data_offer::Event::Offer { mime_type } if mime_type == LIST => list.store(true, Ordering::Relaxed),
            wl_data_offer::Event::Action { dnd_action: WEnum::Value(a) } => ear.now.lock().unwrap().copy = if a.is_empty() { None } else { Some(a == DndAction::Copy) },
            _ => {}
        }
    }
}
impl Dispatch<WlDataSource, Load> for Ear {
    fn event(_: &mut Self, source: &WlDataSource, event: wl_data_source::Event, load: &Load, _: &Connection, _: &QueueHandle<Self>) {
        match event {
            wl_data_source::Event::Send { fd, .. } => {
                let text = load.0.clone();
                std::thread::spawn(move || File::from(fd).write_all(text.as_bytes()));
            }
            wl_data_source::Event::Cancelled | wl_data_source::Event::DndFinished => {
                source.destroy();
                if let Some((s, b)) = &load.1 {
                    s.destroy();
                    b.destroy();
                }
            }
            _ => {}
        }
    }
}
impl Dispatch<WlSeat, ()> for Ear {
    fn event(ear: &mut Self, seat: &WlSeat, event: wl_seat::Event, _: &(), _: &Connection, qh: &QueueHandle<Self>) {
        if let wl_seat::Event::Capabilities { capabilities: WEnum::Value(c) } = event && c.contains(wl_seat::Capability::Pointer) && !ear.mouse {
            ear.mouse = true;
            seat.get_pointer(qh, ());
        }
    }
}
impl Dispatch<WlPointer, ()> for Ear {
    fn event(ear: &mut Self, _: &WlPointer, event: wl_pointer::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        if let wl_pointer::Event::Button { serial, state: WEnum::Value(wl_pointer::ButtonState::Pressed), .. } = event {
            ear.now.lock().unwrap().press = serial;
        }
    }
}
impl Dispatch<WlRegistry, GlobalListContents> for Ear {
    fn event(_: &mut Self, _: &WlRegistry, _: wl_registry::Event, _: &GlobalListContents, _: &Connection, _: &QueueHandle<Self>) {}
}
delegate_noop!(Ear: WlCompositor);
delegate_noop!(Ear: WlDataDeviceManager);
delegate_noop!(Ear: WlShmPool);
delegate_noop!(Ear: ignore WlShm);
delegate_noop!(Ear: ignore WlSurface);
delegate_noop!(Ear: ignore WlBuffer);

#[cfg(test)]
mod tests {
    #[test]
    fn reads_what_others_drop() {
        let list = "# from a browser\r\nfile:///home/me/a%20b.txt\r\nhttps://example.org/x.png\r\nfile://laptop/tmp/%C3%A9\nfile://";
        assert_eq!(super::files(list), ["/home/me/a b.txt", "/tmp/é"].map(std::path::PathBuf::from));
    }
}
