//! Experiment: runs a program behind a Wayland proxy that holds a clipboard write of the program back from the
//! compositor, so that the write stays with the program.
//!
//! The program marks such a write with the custom format [`HOLD_NAME`]. The proxy does not pass its
//! `wl_data_device.set_selection` on, so the compositor never learns of it.
//!
//! The program is told that the write is over, with a `wl_data_source.cancelled` from the proxy, when it makes a write
//! marked with the custom format [`RELEASE_NAME`], or before the proxy passes on the next
//! `wl_data_device.selection`. Every other message is forwarded unchanged.
//!
//! Usage: `WL_PROXY_DEBUG=1 gwctl-wayland-proxy PROGRAM [ARGS...] 2> wayland.log` logs every message except those
//! that draw frames, pointer movement and the release of object ids. The proxy keeps running until it is interrupted.

use {
    std::{
        cell::RefCell,
        collections::HashSet,
        env,
        io::{BufRead, BufReader, PipeReader, Read, Write},
        mem,
        os::fd::{AsFd, AsRawFd, OwnedFd},
        process::Command,
        rc::Rc,
        thread,
    },
    wl_proxy::{
        baseline::Baseline,
        client::Client,
        object::{ConcreteObject, Object, ObjectCoreApi, ObjectRcUtils},
        protocols::wayland::{
            wl_data_device::{WlDataDevice, WlDataDeviceHandler},
            wl_data_device_manager::{WlDataDeviceManager, WlDataDeviceManagerHandler},
            wl_data_offer::WlDataOffer,
            wl_data_source::{WlDataSource, WlDataSourceHandler},
            wl_display::{WlDisplay, WlDisplayHandler},
            wl_registry::{WlRegistry, WlRegistryHandler},
            wl_seat::WlSeat,
        },
        simple::{SimpleCommandExt, SimpleProxy},
        state::ReadableHandler,
    },
};

/// The format under which Chrome puts the names of a write's custom formats on the clipboard, as a JSON object with
/// the names as keys.
const FORMAT_MAP: &str = "application/web;type=\"custom/formatmap\"";

/// The custom format that marks a write the proxy holds back from the compositor.
const HOLD_NAME: &str = "application/x-clipboard-hold";

/// The custom format that marks a write which only tells the proxy that the held write is over.
const RELEASE_NAME: &str = "application/x-clipboard-release";

/// The clipboard writes of one connection that the proxy follows.
#[derive(Default)]
struct Writes {
    /// The unique ids of the data sources that offer the format map.
    with_format_map: HashSet<u64>,
    /// The data sources of held writes, of which the program has not been told yet that they are over.
    held: Vec<Rc<WlDataSource>>,
}

type SharedWrites = Rc<RefCell<Writes>>;

/// The interfaces an application uses to draw a frame. Their messages are left out of the log.
const FRAME_INTERFACES: [&str; 12] = [
    "wl_surface",
    "wl_subsurface",
    "wl_callback",
    "wl_buffer",
    "wl_region",
    "wl_shm_pool",
    "zwp_linux_buffer_params_v1",
    "zwp_linux_dmabuf_feedback_v1",
    "wp_presentation_feedback",
    "wp_viewport",
    "wp_linux_drm_syncobj_surface_v1",
    "wp_linux_drm_syncobj_timeline_v1",
];

/// Single messages that are as frequent as frames: pointer movement and the release of object ids. They are left out
/// of the log too.
const FREQUENT_MESSAGES: [(&str, &str); 3] = [
    ("wl_pointer", "motion"),
    ("wl_pointer", "frame"),
    ("wl_display", "delete_id"),
];

/// Whether this is the log line of a frame message or a frequent message. wl-proxy writes the message as
/// `-> interface#id.message(` or `<= interface#id.message(`.
fn is_left_out(line: &str) -> bool {
    let Some(arrow) = line.find("-> ").or_else(|| line.find("<= ")) else {
        return false;
    };
    let Some((interface, rest)) = line[arrow + 3..].split_once('#') else {
        return false;
    };
    if FRAME_INTERFACES.contains(&interface) {
        return true;
    }
    rest.split_once('.')
        .and_then(|(_id, call)| call.split_once('('))
        .is_some_and(|(message, _)| FREQUENT_MESSAGES.contains(&(interface, message)))
}

/// Routes everything written to stderr, by this program and the one it starts, through a filter that drops the log
/// lines of frame messages and frequent messages. wl-proxy can only log all messages or none, and only to stderr.
fn filter_log() {
    let (reader, writer) = std::io::pipe().expect("could not create the log pipe");
    let mut log = std::io::stderr()
        .as_fd()
        .try_clone_to_owned()
        .map(std::fs::File::from)
        .expect("could not duplicate stderr");
    // SAFETY: both are open file descriptors owned by this process.
    if unsafe { libc::dup2(writer.as_raw_fd(), libc::STDERR_FILENO) } == -1 {
        panic!("could not redirect stderr: {}", std::io::Error::last_os_error());
    }
    thread::spawn(move || {
        for line in BufReader::new(reader).lines() {
            let line = line.expect("could not read the log pipe");
            if !is_left_out(&line) {
                writeln!(log, "{line}").expect("could not write the log");
            }
        }
    });
}

fn main() {
    filter_log();
    let program: Vec<String> = env::args().skip(1).collect();
    let server = SimpleProxy::new(Baseline::ALL_OF_THEM).expect("could not create the proxy");
    eprintln!("gwctl-wayland-proxy: listening on Wayland display {}, stop with Ctrl+C", server.display());
    // The program may be a launcher that returns while the application it started keeps running, so the proxy does
    // not end with it.
    Command::new(&program[0])
        .args(&program[1..])
        .with_wayland_display(server.display())
        .spawn()
        .expect("could not start the program");
    let error = server.run(|| DisplayHandler {
        writes: Default::default(),
    });
    panic!("the proxy failed: {error}");
}

struct DisplayHandler {
    writes: SharedWrites,
}

impl WlDisplayHandler for DisplayHandler {
    fn handle_get_registry(&mut self, slf: &Rc<WlDisplay>, registry: &Rc<WlRegistry>) {
        registry.set_handler(RegistryHandler {
            writes: self.writes.clone(),
        });
        slf.send_get_registry(registry);
    }
}

struct RegistryHandler {
    writes: SharedWrites,
}

impl WlRegistryHandler for RegistryHandler {
    fn handle_bind(&mut self, slf: &Rc<WlRegistry>, name: u32, id: Rc<dyn Object>) {
        if let WlDataDeviceManager::INTERFACE = id.interface() {
            id.downcast::<WlDataDeviceManager>()
                .set_handler(ManagerHandler {
                    writes: self.writes.clone(),
                })
        }
        slf.send_bind(name, id);
    }
}

struct ManagerHandler {
    writes: SharedWrites,
}

impl WlDataDeviceManagerHandler for ManagerHandler {
    fn handle_create_data_source(&mut self, slf: &Rc<WlDataDeviceManager>, id: &Rc<WlDataSource>) {
        id.set_handler(SourceHandler {
            writes: self.writes.clone(),
        });
        slf.send_create_data_source(id);
    }

    fn handle_get_data_device(
        &mut self,
        slf: &Rc<WlDataDeviceManager>,
        id: &Rc<WlDataDevice>,
        seat: &Rc<WlSeat>,
    ) {
        id.set_handler(DeviceHandler {
            writes: self.writes.clone(),
        });
        slf.send_get_data_device(id, seat);
    }
}

struct DeviceHandler {
    writes: SharedWrites,
}

impl WlDataDeviceHandler for DeviceHandler {
    fn handle_set_selection(
        &mut self,
        slf: &Rc<WlDataDevice>,
        source: Option<&Rc<WlDataSource>>,
        serial: u32,
    ) {
        if let Some(source) = source
            && self.writes.borrow().with_format_map.contains(&source.unique_id())
        {
            // Whether and how this write is marked is in its format map, which only the program has.
            MarkedWrite::ask(slf, source, serial, &self.writes);
            return;
        }
        slf.send_set_selection(source, serial);
    }

    fn handle_selection(&mut self, slf: &Rc<WlDataDevice>, id: Option<&Rc<WlDataOffer>>) {
        // The program ignores the announced clipboard while it believes that its own write still stands.
        let held = mem::take(&mut self.writes.borrow_mut().held);
        for source in held {
            eprintln!("gwctl-wayland-proxy: sending the wl_data_source.cancelled below for a held write");
            source.send_cancelled();
        }
        slf.send_selection(id);
    }
}

struct SourceHandler {
    writes: SharedWrites,
}

impl WlDataSourceHandler for SourceHandler {
    fn handle_offer(&mut self, slf: &Rc<WlDataSource>, mime_type: &str) {
        if mime_type == FORMAT_MAP {
            self.writes.borrow_mut().with_format_map.insert(slf.unique_id());
        }
        slf.send_offer(mime_type);
    }

    fn handle_destroy(&mut self, slf: &Rc<WlDataSource>) {
        let mut writes = self.writes.borrow_mut();
        writes.with_format_map.remove(&slf.unique_id());
        writes.held.retain(|source| source.unique_id() != slf.unique_id());
        drop(writes);
        slf.send_destroy();
    }
}

/// A write whose `wl_data_device.set_selection` waits until the program has sent its format map.
struct MarkedWrite {
    client: Rc<Client>,
    device: Rc<WlDataDevice>,
    source: Rc<WlDataSource>,
    serial: u32,
    writes: SharedWrites,
    /// The end of the pipe the program writes the format map into.
    pipe: PipeReader,
    /// The same end of the pipe, for the proxy to wait on.
    pipe_fd: Rc<OwnedFd>,
    format_map: Vec<u8>,
}

impl MarkedWrite {
    /// Asks the program for the format map of the write. The program's messages are suspended until the answer has
    /// arrived, so that nothing overtakes the waiting message.
    fn ask(device: &Rc<WlDataDevice>, source: &Rc<WlDataSource>, serial: u32, writes: &SharedWrites) {
        let (pipe, answer) = std::io::pipe().expect("could not create the pipe for the format map");
        let pipe_fd = pipe.try_clone().expect("could not duplicate the pipe");
        let client = device.client().expect("the data device has no client");
        eprintln!("gwctl-wayland-proxy: the wl_data_device.set_selection above waits, asking for the format map");
        source.send_send(FORMAT_MAP, &Rc::new(OwnedFd::from(answer)));
        client.set_suspended(true);
        Box::new(MarkedWrite {
            client,
            device: device.clone(),
            source: source.clone(),
            serial,
            writes: writes.clone(),
            pipe,
            pipe_fd: Rc::new(OwnedFd::from(pipe_fd)),
            format_map: Vec::new(),
        })
        .wait();
    }

    fn wait(self: Box<Self>) {
        let state = self.device.state().clone();
        let pipe_fd = self.pipe_fd.clone();
        state
            .add_readable_fd(&pipe_fd, *self)
            .expect("could not wait for the format map");
    }

    /// Ends the held write, holds this write or passes it on, depending on the names in the format map.
    fn decide(self) {
        let format_map = String::from_utf8_lossy(&self.format_map);
        // The closing quote keeps a longer name that starts the same from matching.
        let has_name = |name: &str| format_map.contains(&format!("{name}\""));
        if has_name(RELEASE_NAME) {
            eprintln!("gwctl-wayland-proxy: the write is marked as release, sending the wl_data_source.cancelled below");
            self.source.send_cancelled();
        } else if has_name(HOLD_NAME) {
            eprintln!("gwctl-wayland-proxy: the write is marked as hold, not passing its wl_data_device.set_selection on");
            self.writes.borrow_mut().held.push(self.source.clone());
        } else {
            eprintln!("gwctl-wayland-proxy: the write is not marked, passing its wl_data_device.set_selection on below");
            self.device.send_set_selection(Some(&self.source), self.serial);
        }
        self.client.set_suspended(false);
    }
}

impl ReadableHandler for MarkedWrite {
    fn readable(mut self: Box<Self>) {
        let mut chunk = [0; 4096];
        let length = self.pipe.read(&mut chunk).expect("could not read the format map");
        if length == 0 {
            // The program has closed its end of the pipe: the format map is complete.
            self.decide();
            return;
        }
        self.format_map.extend_from_slice(&chunk[..length]);
        self.wait();
    }
}
