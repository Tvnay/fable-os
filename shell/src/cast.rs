//! Copies a screen or one window to PipeWire for as long as an app shares it.
//! The window manager draws straight into the memory the app reads, so no picture is copied twice.
use pipewire::{
    context::ContextRc,
    keys,
    main_loop::MainLoopRc,
    properties::properties,
    spa::{
        param::{ParamType, format::{FormatProperties, MediaSubtype, MediaType}, video::VideoFormat},
        pod::{ChoiceValue, Object, Pod, Property, Value, serialize::PodSerializer},
        utils::{Choice, ChoiceEnum, ChoiceFlags, Direction, Fraction, Id, Rectangle, SpaTypes},
    },
    stream::{StreamFlags, StreamRc, StreamState},
    sys::pw_buffer,
};
use smithay_client_toolkit::reexports::{
    client::{
        Connection, Dispatch, EventQueue, QueueHandle, WEnum, delegate_noop, event_created_child,
        protocol::{wl_buffer::WlBuffer, wl_output::{self, WlOutput}, wl_registry::{self, WlRegistry}, wl_shm::{self, WlShm}, wl_shm_pool::WlShmPool},
    },
    protocols::ext::{
        foreign_toplevel_list::v1::client::{ext_foreign_toplevel_handle_v1::{self as handle, ExtForeignToplevelHandleV1 as Handle}, ext_foreign_toplevel_list_v1::{self as list, ExtForeignToplevelListV1 as List}},
        image_capture_source::v1::client::{ext_foreign_toplevel_image_capture_source_manager_v1::ExtForeignToplevelImageCaptureSourceManagerV1 as WindowSources, ext_image_capture_source_v1::ExtImageCaptureSourceV1 as Source, ext_output_image_capture_source_manager_v1::ExtOutputImageCaptureSourceManagerV1 as ScreenSources},
        image_copy_capture::v1::client::{ext_image_copy_capture_frame_v1::{self as frame, ExtImageCopyCaptureFrameV1 as Frame}, ext_image_copy_capture_manager_v1::{ExtImageCopyCaptureManagerV1 as Copier, Options}, ext_image_copy_capture_session_v1::{self as session, ExtImageCopyCaptureSessionV1 as Session}},
    },
};
use std::{
    cell::RefCell,
    collections::HashMap,
    io::Cursor,
    os::fd::{AsFd, AsRawFd, FromRawFd, OwnedFd},
    rc::Rc,
    sync::{Arc, atomic::{AtomicBool, Ordering}, mpsc::Sender},
    time::{Duration, Instant},
};

type Error = Box<dyn std::error::Error>;
/// A shared screen this fast is smooth, and faster only costs battery.
const TICK: Duration = Duration::from_millis(33);

#[derive(Default)]
pub struct Screen { pub name: String, pub about: String, output: Option<WlOutput> }
#[derive(Default)]
pub struct Window { pub id: String, pub title: String, pub app: String, handle: Option<Handle>, gone: bool }
/// What the window manager told.
#[derive(Default)]
struct Told {
    screens: Vec<Screen>,
    windows: Vec<Window>,
    shm: Option<WlShm>,
    copier: Option<Copier>,
    of_screen: Option<ScreenSources>,
    of_window: Option<WindowSources>,
    size: (u32, u32),
    format: Option<wl_shm::Format>,
    ready: bool,
    over: bool,
    /// How the screen is turned, in numbers that Wayland and PipeWire share.
    turned: u32,
    /// How the last picture went.
    drawn: Option<bool>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum What { Screen(String), Window(String) }
impl What {
    pub fn text(&self) -> String { match self { What::Screen(n) => format!("screen {n}"), What::Window(n) => format!("window {n}") } }
}

fn meet() -> Result<(Connection, EventQueue<Told>, Told), Error> {
    let c = Connection::connect_to_env()?;
    let mut q = c.new_event_queue();
    c.display().get_registry(&q.handle(), ());
    let mut told = Told::default();
    // The things there are, and then what they are called.
    for _ in 0..3 { q.roundtrip(&mut told)?; }
    told.windows.retain(|w| !w.gone && !w.id.is_empty());
    Ok((c, q, told))
}
/// All screens and windows that can be shared.
pub fn all() -> Result<(Vec<Screen>, Vec<Window>), Error> {
    let (_c, _q, t) = meet()?;
    Ok((t.screens, t.windows))
}

fn pod(v: Object) -> Result<Vec<u8>, Error> { Ok(PodSerializer::serialize(Cursor::new(vec![]), &Value::Object(v)).map_err(|e| format!("{e:?}"))?.0.into_inner()) }
fn look(size: (u32, u32), format: VideoFormat) -> Result<Vec<u8>, Error> {
    let id = |n: u32| Value::Id(Id(n));
    let p = |k: FormatProperties, v| Property::new(k.as_raw(), v);
    let f = |n| Fraction { num: n, denom: 1 };
    pod(Object { type_: SpaTypes::ObjectParamFormat.as_raw(), id: ParamType::EnumFormat.as_raw(), properties: vec![
        p(FormatProperties::MediaType, id(MediaType::Video.as_raw())),
        p(FormatProperties::MediaSubtype, id(MediaSubtype::Raw.as_raw())),
        p(FormatProperties::VideoFormat, id(format.as_raw())),
        p(FormatProperties::VideoSize, Value::Rectangle(Rectangle { width: size.0, height: size.1 })),
        // Pictures come when something moves, not by the clock.
        p(FormatProperties::VideoFramerate, Value::Fraction(f(0))),
        p(FormatProperties::VideoMaxFramerate, Value::Choice(ChoiceValue::Fraction(Choice(ChoiceFlags::empty(), ChoiceEnum::Range { default: f(30), min: f(1), max: f(60) })))),
    ] })
}
fn memory(size: (u32, u32)) -> Result<Vec<u8>, Error> {
    use pipewire::spa::sys::*;
    let int = |n: u32| Value::Int(n as i32);
    pod(Object { type_: SpaTypes::ObjectParamBuffers.as_raw(), id: ParamType::Buffers.as_raw(), properties: vec![
        Property::new(SPA_PARAM_BUFFERS_buffers, Value::Choice(ChoiceValue::Int(Choice(ChoiceFlags::empty(), ChoiceEnum::Range { default: 4, min: 2, max: 8 })))),
        Property::new(SPA_PARAM_BUFFERS_blocks, int(1)),
        Property::new(SPA_PARAM_BUFFERS_size, int(size.0 * 4 * size.1)),
        Property::new(SPA_PARAM_BUFFERS_stride, int(size.0 * 4)),
        Property::new(SPA_PARAM_BUFFERS_dataType, Value::Choice(ChoiceValue::Int(Choice(ChoiceFlags::empty(), ChoiceEnum::Flags { default: 1 << SPA_DATA_MemFd, flags: vec![] })))),
    ] })
}
/// Asks for a place to say how the picture is turned.
fn turning() -> Result<Vec<u8>, Error> {
    use pipewire::spa::sys::*;
    pod(Object { type_: SpaTypes::ObjectParamMeta.as_raw(), id: ParamType::Meta.as_raw(), properties: vec![
        Property::new(SPA_PARAM_META_type, Value::Id(Id(SPA_META_VideoTransform))),
        Property::new(SPA_PARAM_META_size, Value::Int(size_of::<spa_meta_videotransform>() as i32)),
    ] })
}
/// The same bytes in the words of both sides. No others: apps do not know them.
fn both(f: wl_shm::Format) -> Option<VideoFormat> {
    use wl_shm::Format as F;
    Some(match f { F::Xbgr8888 => VideoFormat::RGBx, F::Xrgb8888 => VideoFormat::BGRx, F::Abgr8888 => VideoFormat::RGBA, F::Argb8888 => VideoFormat::BGRA, _ => return None })
}

/// What PipeWire said since the last look; its callbacks may come in the middle of a call to it.
enum Said { State(StreamState), Format, Taken(*mut pw_buffer) }

/// Shares until `stop`, or until the window closes. Tells the number apps find the picture by, and its size.
pub fn cast(what: &What, pointer: bool, stop: &AtomicBool, tell: &Sender<(u32, (u32, u32))>) -> Result<(), Error> {
    let (c, mut q, mut told) = meet()?;
    let qh = q.handle();
    let source = match what {
        What::Screen(n) => told.of_screen.as_ref().ok_or("no screens to share")?.create_source(told.screens.iter().find(|s| s.name == *n).and_then(|s| s.output.as_ref()).ok_or("this screen is gone")?, &qh, ()),
        What::Window(n) => told.of_window.as_ref().ok_or("no windows to share")?.create_source(told.windows.iter().find(|w| w.id == *n).and_then(|w| w.handle.as_ref()).ok_or("this window is gone")?, &qh, ()),
    };
    let session = told.copier.as_ref().ok_or("the window manager cannot copy pictures")?.create_session(&source, if pointer { Options::PaintCursors } else { Options::empty() }, &qh, ());
    let shm = told.shm.clone().ok_or("no shared memory")?;
    while !told.ready && !told.over { q.blocking_dispatch(&mut told)?; }

    let mainloop = MainLoopRc::new(None)?;
    let core = ContextRc::new(&mainloop, None)?.connect_rc(None)?;
    let stream = StreamRc::new(core, "fable-share", properties! { *keys::MEDIA_CLASS => "Video/Source", *keys::MEDIA_ROLE => "Screen" })?;
    let said: Rc<RefCell<Vec<Said>>> = Rc::default();
    let buffers: Rc<RefCell<HashMap<*mut pw_buffer, (WlBuffer, OwnedFd)>>> = Rc::default();
    let shape = Rc::new(RefCell::new((told.size, told.format.ok_or("no kind of picture both sides know")?)));
    let (s1, s2, s3, b1, b2, sh, h) = (said.clone(), said.clone(), said.clone(), buffers.clone(), buffers.clone(), shape.clone(), qh.clone());
    let _listener = stream.add_local_listener::<()>()
        .state_changed(move |_, _, _, new| s1.borrow_mut().push(Said::State(new)))
        .param_changed(move |_, _, id, p| if id == ParamType::Format.as_raw() && p.is_some() { s2.borrow_mut().push(Said::Format) })
        .add_buffer(move |_, _, b| {
            let ((w, height), format) = *sh.borrow();
            let bytes = w * 4 * height;
            // SAFETY: PipeWire keeps the buffer and its one block until it calls remove_buffer.
            let d = unsafe { &mut *(*(*b).buffer).datas };
            let fd = unsafe { libc::memfd_create(c"fable-share".as_ptr(), libc::MFD_CLOEXEC) };
            if fd < 0 { return eprintln!("fable-portal: {}", std::io::Error::last_os_error()) }
            let fd = unsafe { OwnedFd::from_raw_fd(fd) };
            if unsafe { libc::ftruncate(fd.as_raw_fd(), bytes as i64) } != 0 { return eprintln!("fable-portal: {}", std::io::Error::last_os_error()) }
            (d.type_, d.flags, d.fd, d.mapoffset, d.maxsize, d.data) = (pipewire::spa::sys::SPA_DATA_MemFd, pipewire::spa::sys::SPA_DATA_FLAG_READWRITE, fd.as_raw_fd() as _, 0, bytes, std::ptr::null_mut());
            let pool = shm.create_pool(fd.as_fd(), bytes as i32, &h, ());
            let buffer = pool.create_buffer(0, w as i32, height as i32, w as i32 * 4, format, &h, ());
            pool.destroy();
            b1.borrow_mut().insert(b, (buffer, fd));
        })
        .remove_buffer(move |_, _, b| {
            if let Some((buffer, _)) = b2.borrow_mut().remove(&b) { buffer.destroy() }
            s3.borrow_mut().push(Said::Taken(b));
        })
        .register()?;
    let known = |told: &Told| both(told.format?);
    let first = look(told.size, known(&told).ok_or("no kind of picture both sides know")?)?;
    stream.connect(Direction::Output, None, StreamFlags::DRIVER | StreamFlags::ALLOC_BUFFERS, &mut [Pod::from_bytes(&first).ok_or("bad format")?])?;
    let _io = mainloop.loop_().add_io(c.as_fd().as_raw_fd(), pipewire::spa::support::system::IoFlags::IN, |_| {});

    let (mut streaming, mut introduced) = (false, false);
    // The buffer that is ours to fill, the picture on its way into it, and when the last one began.
    let (mut held, mut drawing, mut last): (Option<*mut pw_buffer>, Option<Frame>, Option<Instant>) = (None, None, None);
    while !stop.load(Ordering::Relaxed) && !told.over {
        let wait = match (streaming, &drawing) { (true, None) => TICK.saturating_sub(last.map_or(TICK, |l| l.elapsed())).max(Duration::from_millis(2)), _ => Duration::from_millis(200) };
        c.flush()?;
        mainloop.loop_().iterate(pipewire::loop_::Timeout::Finite(wait));
        if let Some(g) = q.prepare_read() { match g.read() { Err(smithay_client_toolkit::reexports::client::backend::WaylandError::Io(e)) if e.kind() == std::io::ErrorKind::WouldBlock => (), r => { r?; } } }
        q.dispatch_pending(&mut told)?;

        let news: Vec<Said> = said.borrow_mut().drain(..).collect();
        for s in news {
            match s {
                Said::State(StreamState::Paused) => {
                    streaming = false;
                    if !introduced { introduced = true; tell.send((stream.node_id(), told.size))? }
                }
                Said::State(StreamState::Streaming) => streaming = true,
                Said::State(StreamState::Error(e)) => return Err(e.into()),
                Said::State(StreamState::Unconnected) => return Ok(()),
                Said::State(_) => (),
                Said::Format => { let m = memory(shape.borrow().0)?; let v = turning()?; stream.update_params(&mut [Pod::from_bytes(&m).ok_or("bad buffers")?, Pod::from_bytes(&v).ok_or("bad meta")?])? }
                Said::Taken(b) => if held == Some(b) { held = None; if let Some(f) = drawing.take() { f.destroy() } told.drawn = None },
            }
        }
        if let Some(ok) = told.drawn.take() {
            if let Some(f) = drawing.take() { f.destroy() }
            // A failed picture is tried again into the same buffer.
            if ok && let Some(b) = held.take() {
                let ((w, height), _) = *shape.borrow();
                // SAFETY: `held` is only set while PipeWire has lent the buffer to us.
                unsafe {
                    let chunk = &mut *(*(*(*b).buffer).datas).chunk;
                    (chunk.offset, chunk.stride, chunk.size, chunk.flags) = (0, w as i32 * 4, w * 4 * height, 0);
                    let all = &*(*b).buffer;
                    if all.n_metas > 0 && let Some(m) = std::slice::from_raw_parts(all.metas, all.n_metas as usize).iter().find(|m| m.type_ == pipewire::spa::sys::SPA_META_VideoTransform) {
                        (*m.data.cast::<pipewire::spa::sys::spa_meta_videotransform>()).transform = told.turned;
                    }
                    stream.queue_raw_buffer(b);
                }
            }
        }
        // The window got another size.
        if told.ready && let Some(f) = told.format && *shape.borrow() != (told.size, f) {
            if let Some(f) = drawing.take() { f.destroy() }
            told.drawn = None;
            *shape.borrow_mut() = (told.size, f);
            let l = look(told.size, both(f).ok_or("no kind of picture both sides know")?)?;
            stream.update_params(&mut [Pod::from_bytes(&l).ok_or("bad format")?])?;
            continue;
        }
        if streaming && drawing.is_none() && last.is_none_or(|l| l.elapsed() >= TICK) {
            if held.is_none() { held = Some(unsafe { stream.dequeue_raw_buffer() }).filter(|b| !b.is_null()) }
            let buffers = buffers.borrow();
            if let Some((buffer, _)) = held.and_then(|b| buffers.get(&b)) {
                let ((w, height), _) = *shape.borrow();
                let f = session.create_frame(&qh, ());
                f.attach_buffer(buffer);
                f.damage_buffer(0, 0, w as i32, height as i32);
                f.capture();
                (drawing, last) = (Some(f), Some(Instant::now()));
            }
        }
    }
    let _ = stream.disconnect();
    Ok(())
}

// ---- What the window manager says

impl Dispatch<WlRegistry, ()> for Told {
    fn event(t: &mut Self, r: &WlRegistry, e: wl_registry::Event, _: &(), _: &Connection, qh: &QueueHandle<Self>) {
        let wl_registry::Event::Global { name, interface, version } = e else { return };
        match interface.as_str() {
            "wl_output" if version >= 4 => { let n = t.screens.len(); t.screens.push(Screen { output: Some(r.bind(name, 4, qh, n)), ..Default::default() }) }
            "wl_shm" => t.shm = Some(r.bind(name, 1, qh, ())),
            "ext_foreign_toplevel_list_v1" => { r.bind::<List, _, _>(name, 1, qh, ()); }
            "ext_image_copy_capture_manager_v1" => t.copier = Some(r.bind(name, 1, qh, ())),
            "ext_output_image_capture_source_manager_v1" => t.of_screen = Some(r.bind(name, 1, qh, ())),
            "ext_foreign_toplevel_image_capture_source_manager_v1" => t.of_window = Some(r.bind(name, 1, qh, ())),
            _ => (),
        }
    }
}
impl Dispatch<WlOutput, usize> for Told {
    fn event(t: &mut Self, _: &WlOutput, e: wl_output::Event, i: &usize, _: &Connection, _: &QueueHandle<Self>) {
        match e { wl_output::Event::Name { name } => t.screens[*i].name = name, wl_output::Event::Description { description } => t.screens[*i].about = description, _ => () }
    }
}
impl Dispatch<List, ()> for Told {
    fn event(t: &mut Self, _: &List, e: list::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        if let list::Event::Toplevel { toplevel } = e { t.windows.push(Window { handle: Some(toplevel), ..Default::default() }) }
    }
    event_created_child!(Told, List, [list::EVT_TOPLEVEL_OPCODE => (Handle, ())]);
}
impl Dispatch<Handle, ()> for Told {
    fn event(t: &mut Self, h: &Handle, e: handle::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        let Some(w) = t.windows.iter_mut().find(|w| w.handle.as_ref() == Some(h)) else { return };
        match e { handle::Event::Title { title } => w.title = title, handle::Event::AppId { app_id } => w.app = app_id, handle::Event::Identifier { identifier } => w.id = identifier, handle::Event::Closed => w.gone = true, _ => () }
    }
}
impl Dispatch<Session, ()> for Told {
    fn event(t: &mut Self, _: &Session, e: session::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        // A new list of what is possible starts after the last one was done.
        if t.ready && matches!(e, session::Event::BufferSize { .. } | session::Event::ShmFormat { .. } | session::Event::DmabufDevice { .. } | session::Event::DmabufFormat { .. }) { (t.ready, t.format) = (false, None) }
        match e {
            session::Event::BufferSize { width, height } => t.size = (width, height),
            session::Event::ShmFormat { format: WEnum::Value(f) } if both(f).is_some() => { t.format.get_or_insert(f); }
            session::Event::Done => t.ready = true,
            session::Event::Stopped => t.over = true,
            _ => (),
        }
    }
}
impl Dispatch<Frame, ()> for Told {
    fn event(t: &mut Self, _: &Frame, e: frame::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        match e { frame::Event::Transform { transform } => t.turned = transform.into(), frame::Event::Ready => t.drawn = Some(true), frame::Event::Failed { reason } => { t.over |= reason == WEnum::Value(frame::FailureReason::Stopped); t.drawn = Some(false) } _ => () }
    }
}
delegate_noop!(Told: ignore WlShm);
delegate_noop!(Told: ignore WlShmPool);
delegate_noop!(Told: ignore WlBuffer);
delegate_noop!(Told: ignore Copier);
delegate_noop!(Told: ignore ScreenSources);
delegate_noop!(Told: ignore WindowSources);
delegate_noop!(Told: ignore Source);

/// A thread that shares one thing. `over` is called when it ends.
pub fn start(what: What, pointer: bool, stop: Arc<AtomicBool>, over: impl FnOnce() + Send + 'static) -> Option<(u32, (u32, u32))> {
    let (tell, hear) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        if let Err(e) = cast(&what, pointer, &stop, &tell) { eprintln!("fable-portal: sharing {what:?}: {e}") }
        drop(tell);
        over();
    });
    hear.recv_timeout(Duration::from_secs(10)).ok()
}
