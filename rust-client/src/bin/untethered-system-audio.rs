//! Whole-system stream audio (calls plan C2): everything the desktop plays,
//! except Untethered, as one stream for a screen share's sound.
//!
//! The venmic approach, which Vesktop uses for Discord on Linux: a virtual
//! sink of our own, with every application's playback linked to it as well
//! as to wherever it already plays, so nothing the listener hears changes.
//! New applications are linked as they start, and PipeWire drops the links
//! of those that stop. The sink's monitor is recorded and written to stdout
//! as raw PCM (s16le, 48 kHz, mono), which Untethered publishes as the share's
//! sound.
//!
//! Untethered's own playback never reaches it, or call participants would
//! hear themselves: the call, ringing and notification sounds all play
//! through `pacat --client-name=Untethered…`, and any stream whose
//! application name starts with "Untethered", or whose process is the
//! parent (Untethered) or one of its descendants, is left out.
//!
//! The sink's media class is `Audio/Sink/Internal`: it is no output device,
//! so desktop sound settings don't offer it and the session manager never
//! makes it the default, which would move every stream (ours too) into it.
//!
//! Nothing lingers: the sink, the links and the recorder belong to this
//! process's PipeWire connection, so they go when it exits, however it
//! exits. It exits when its parent does (stdin closes, or the parent
//! changes) and when stdout closes.
//!
//! PipeWire is libpipewire's default (`PIPEWIRE_REMOTE`, else `pipewire-0`),
//! the one PipeWire's Pulse server plays into. `UNTETHERED_SYSTEM_AUDIO_REMOTE`
//! names another, for the call fixtures' private audio server.
//!
//! Exit status: 2 without PipeWire, 3 when the sink or its recorder can't be
//! set up, 4 when PipeWire or the sink goes away.
//!
//! libwebrtc embeds its own PipeWire symbols, so the client keeps the system
//! libpipewire in helper processes like this one (see `untethered-cameras`).

/// Which of the sink's two channels an application's output port feeds,
/// by the port's `audio.channel`: left (FL, RL, SL…), right, or both (MONO,
/// FC, LFE and anything unpositioned).
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
fn feeds(output: &str, input: &str) -> bool {
    match output.chars().last() {
        Some('L') => input == "FL",
        Some('R') => input == "FR",
        _ => true,
    }
}

/// Whether a playback stream is Untethered's own, by its application name.
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
fn untethered(app: Option<&str>) -> bool {
    app.is_some_and(|name| name.starts_with("Untethered"))
}

/// Whether `pid` is `parent` or descends from it, by `/proc/<pid>/stat`.
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
fn descends(mut pid: u32, parent: u32, ppid: impl Fn(u32) -> Option<u32>) -> bool {
    for _ in 0..64 {
        if pid == parent {
            return true;
        }
        match ppid(pid) {
            Some(next) if next > 1 && next != pid => pid = next,
            _ => return false,
        }
    }
    false
}

#[cfg(target_os = "linux")]
mod linux {
    use super::{descends, feeds, untethered};
    use pipewire as pw;
    use pw::{properties::properties, spa, types::ObjectType};
    use std::{
        cell::{Cell, RefCell},
        collections::HashMap,
        io::Write,
        os::fd::AsRawFd,
        rc::{Rc, Weak},
        sync::mpsc,
        time::{Duration, Instant},
    };

    const LINK_FACTORY: &str = "link-factory";
    const STREAM_CLASS: &str = "Stream/Output/Audio";

    fn log(line: std::fmt::Arguments) {
        eprintln!("untethered-system-audio: {line}");
    }

    fn ppid(pid: u32) -> Option<u32> {
        let stat = std::fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
        // The command name, in parentheses, may itself hold spaces.
        stat.rsplit_once(')')?
            .1
            .split_whitespace()
            .nth(1)?
            .parse()
            .ok()
    }

    /// A playback stream: whether it's linked (`None` until its properties
    /// arrive), and the proxy that reads them.
    struct Stream {
        name: String,
        include: Option<bool>,
        _node: Option<pw::node::Node>,
        _listener: Option<pw::node::NodeListener>,
    }

    struct Port {
        node: u32,
        channel: String,
    }

    #[derive(Default)]
    struct Graph {
        /// The sink's node, once the registry shows it.
        sink: Option<u32>,
        /// The sink's input ports, by id.
        inputs: HashMap<u32, Port>,
        /// Playback streams, by node id.
        streams: HashMap<u32, Stream>,
        /// Playback streams' output ports, by id.
        outputs: HashMap<u32, Port>,
        /// Our links, by (output port, input port).
        links: HashMap<(u32, u32), pw::link::Link>,
    }

    impl Graph {
        /// Link every included stream's ports to the sink, and drop links
        /// whose stream turned out to be ours.
        fn reconcile(&mut self, core: &pw::core::Core) {
            let Some(sink) = self.sink else { return };
            let mut wanted = Vec::new();
            for (&out, port) in &self.outputs {
                if self.streams.get(&port.node).and_then(|s| s.include) != Some(true) {
                    continue;
                }
                for (&input, target) in &self.inputs {
                    if feeds(&port.channel, &target.channel) {
                        wanted.push((out, port.node, input));
                    }
                }
            }
            self.links
                .retain(|key, _| wanted.iter().any(|w| (w.0, w.2) == *key));
            for (out, node, input) in wanted {
                if self.links.contains_key(&(out, input)) {
                    continue;
                }
                let props = properties! {
                    "link.output.node" => node.to_string(),
                    "link.output.port" => out.to_string(),
                    "link.input.node" => sink.to_string(),
                    "link.input.port" => input.to_string(),
                    "object.linger" => "false",
                };
                match core.create_object::<pw::link::Link>(LINK_FACTORY, &props) {
                    Ok(link) => {
                        let name = self.streams.get(&node).map_or("", |s| s.name.as_str());
                        let channel = self.inputs.get(&input).map_or("", |p| p.channel.as_str());
                        log(format_args!(
                            "linked {name} ({node}) port {out} to {channel}"
                        ));
                        self.links.insert((out, input), link);
                    }
                    Err(e) => log(format_args!("couldn't link port {out}: {e}")),
                }
            }
        }

        fn remove(&mut self, id: u32) {
            if self.sink == Some(id) {
                self.sink = None;
            }
            self.inputs.remove(&id);
            self.outputs.remove(&id);
            if self.streams.remove(&id).is_some() {
                self.outputs.retain(|_, p| p.node != id);
            }
            // PipeWire already removed links whose port went.
            self.links
                .retain(|(out, input), _| *out != id && *input != id);
        }
    }

    pub fn run() -> i32 {
        // An inherited PIPEWIRE_REMOTE would win over a `remote.name`.
        if let Some(remote) =
            std::env::var_os("UNTETHERED_SYSTEM_AUDIO_REMOTE").filter(|r| !r.is_empty())
        {
            // SAFETY: nothing else runs yet; no other thread reads the
            // environment.
            unsafe { std::env::set_var("PIPEWIRE_REMOTE", remote) };
        }
        pw::init();
        let parent = std::os::unix::process::parent_id();
        let Ok(main) = pw::main_loop::MainLoopRc::new(None) else {
            return 2;
        };
        let Ok(context) = pw::context::ContextRc::new(&main, None) else {
            return 2;
        };
        let core = match context.connect_rc(None) {
            Ok(core) => core,
            Err(e) => {
                log(format_args!("no PipeWire: {e}"));
                return 2;
            }
        };
        let Ok(registry) = core.get_registry_rc() else {
            return 2;
        };
        let status = Rc::new(Cell::new(0));
        let quit: Rc<dyn Fn(i32)> = {
            let main = main.downgrade();
            let status = status.clone();
            Rc::new(move |code| {
                if status.get() == 0 {
                    status.set(code);
                }
                if let Some(main) = main.upgrade() {
                    main.quit();
                }
            })
        };

        let sink_name = format!("untethered-system-audio-{}", std::process::id());
        let sink = match core.create_object::<pw::node::Node>(
            "adapter",
            &properties! {
                "factory.name" => "support.null-audio-sink",
                "node.name" => sink_name.as_str(),
                "node.description" => "Untethered: stream audio",
                "media.class" => "Audio/Sink/Internal",
                "audio.position" => "FL,FR",
                "monitor.channel-volumes" => "false",
                "node.virtual" => "true",
                "object.linger" => "false",
            },
        ) {
            Ok(sink) => sink,
            Err(e) => {
                log(format_args!("couldn't create the sink: {e}"));
                return 3;
            }
        };
        let sink_proxy = pw::proxy::ProxyT::upcast_ref(&sink).id();
        let _core_errors = core
            .add_listener_local()
            .error({
                let quit = quit.clone();
                move |id, _seq, res, message| {
                    if id == pw::core::PW_ID_CORE {
                        log(format_args!("PipeWire went away: {message}"));
                        quit(4);
                    } else if id == sink_proxy {
                        log(format_args!("the sink failed ({res}): {message}"));
                        quit(3);
                    }
                }
            })
            .register();

        let graph = Rc::new(RefCell::new(Graph::default()));
        // The registry's callbacks bind nodes through it and link through
        // the core; they hold weak references, as the graph's node
        // listeners do.
        let _registry_events = registry
            .add_listener_local()
            .global({
                let graph = Rc::downgrade(&graph);
                let registry = registry.downgrade();
                let core = core.downgrade();
                let sink_name = sink_name.clone();
                move |global| {
                    let (Some(graph), Some(registry), Some(core)) =
                        (graph.upgrade(), registry.upgrade(), core.upgrade())
                    else {
                        return;
                    };
                    let Some(props) = global.props else { return };
                    let mut g = graph.borrow_mut();
                    match global.type_ {
                        ObjectType::Node => {
                            let name = props.get("node.name").unwrap_or("");
                            if name == sink_name {
                                g.sink = Some(global.id);
                            } else if props.get("media.class") == Some(STREAM_CLASS) {
                                let app = props.get("application.name");
                                let label = app.unwrap_or(name).to_owned();
                                // Ours by name: never linked, not even
                                // while its process is looked up.
                                let mut stream = Stream {
                                    name: label,
                                    include: untethered(app).then_some(false),
                                    _node: None,
                                    _listener: None,
                                };
                                if stream.include.is_none() {
                                    stream.bind(&registry, global, &graph, &core, parent);
                                } else {
                                    log(format_args!(
                                        "leaving out {name} ({}): Untethered's",
                                        global.id
                                    ));
                                }
                                g.streams.insert(global.id, stream);
                            }
                        }
                        ObjectType::Port => {
                            let Some(node) = props.get("node.id").and_then(|n| n.parse().ok())
                            else {
                                return;
                            };
                            let audio =
                                props.get("format.dsp").is_some_and(|f| f.contains("audio"));
                            let port = Port {
                                node,
                                channel: props.get("audio.channel").unwrap_or("").to_owned(),
                            };
                            let direction = props.get("port.direction");
                            let monitor = props.get("port.monitor") == Some("true");
                            if Some(node) == g.sink && direction == Some("in") && audio {
                                g.inputs.insert(global.id, port);
                            } else if g.streams.contains_key(&node)
                                && direction == Some("out")
                                && audio
                                && !monitor
                            {
                                g.outputs.insert(global.id, port);
                            } else {
                                return;
                            }
                        }
                        _ => return,
                    }
                    g.reconcile(&core);
                }
            })
            .global_remove({
                let graph = Rc::downgrade(&graph);
                let quit = quit.clone();
                move |id| {
                    let Some(graph) = graph.upgrade() else { return };
                    let mut g = graph.borrow_mut();
                    let had_sink = g.sink.is_some();
                    g.remove(id);
                    if had_sink && g.sink.is_none() {
                        log(format_args!("the sink went away"));
                        quit(4);
                    }
                }
            })
            .register();

        // Wait for the registry to show the sink before recording its
        // monitor: a recorder whose target isn't there yet could be linked
        // to the default microphone instead.
        let started = Instant::now();
        while graph.borrow().sink.is_none() && status.get() == 0 {
            if started.elapsed() > Duration::from_secs(5) {
                log(format_args!("the sink didn't appear"));
                return 3;
            }
            main.loop_().iterate(Duration::from_millis(50));
        }
        if status.get() != 0 {
            return status.get();
        }

        // The writer thread keeps a slow reader from stalling PipeWire's
        // loop: what doesn't fit is dropped.
        let (pcm, frames) = mpsc::sync_channel::<Vec<u8>>(64);
        std::thread::spawn(move || {
            let mut out = std::io::stdout().lock();
            for frame in frames {
                if out.write_all(&frame).and_then(|()| out.flush()).is_err() {
                    // Untethered stopped reading: nothing to do any more.
                    std::process::exit(0);
                }
            }
        });
        let recorder = match pw::stream::StreamRc::new(
            core.clone(),
            "Untethered stream audio",
            properties! {
                *pw::keys::MEDIA_TYPE => "Audio",
                *pw::keys::MEDIA_CATEGORY => "Capture",
                *pw::keys::MEDIA_ROLE => "Production",
                *pw::keys::NODE_NAME => format!("{sink_name}-recorder"),
                *pw::keys::APP_NAME => "Untethered",
                "media.name" => "Stream audio",
                "target.object" => sink_name.as_str(),
                "stream.capture.sink" => "true",
                // Never the microphone instead, and never moved.
                "node.dont-fallback" => "true",
                "node.dont-reconnect" => "true",
                "node.dont-move" => "true",
            },
        ) {
            Ok(stream) => stream,
            Err(e) => {
                log(format_args!("couldn't create the recorder: {e}"));
                return 3;
            }
        };
        let recorder_events = recorder
            .add_local_listener::<()>()
            .state_changed({
                let quit = quit.clone();
                move |_, _, _, state| {
                    if let pw::stream::StreamState::Error(e) = state {
                        log(format_args!("the recorder failed: {e}"));
                        quit(3);
                    }
                }
            })
            .process(move |stream, _| {
                let Some(mut buffer) = stream.dequeue_buffer() else {
                    return;
                };
                let Some(data) = buffer.datas_mut().first_mut() else {
                    return;
                };
                let (offset, size) = (data.chunk().offset() as usize, data.chunk().size() as usize);
                if let Some(bytes) = data.data()
                    && let Some(frame) = bytes.get(offset..offset + size)
                    && !frame.is_empty()
                {
                    let _ = pcm.try_send(frame.to_vec());
                }
            })
            .register();
        let Ok(_recorder_events) = recorder_events else {
            return 3;
        };
        let mut info = spa::param::audio::AudioInfoRaw::new();
        info.set_format(spa::param::audio::AudioFormat::S16LE);
        info.set_rate(48000);
        info.set_channels(1);
        let mut position = [0; 64];
        position[0] = spa::sys::SPA_AUDIO_CHANNEL_MONO;
        info.set_position(position);
        let format = spa::pod::serialize::PodSerializer::serialize(
            std::io::Cursor::new(Vec::new()),
            &spa::pod::Value::Object(spa::pod::Object {
                type_: spa::utils::SpaTypes::ObjectParamFormat.as_raw(),
                id: spa::param::ParamType::EnumFormat.as_raw(),
                properties: info.into(),
            }),
        )
        .map(|(cursor, _)| cursor.into_inner());
        let Some(format) = format.ok() else { return 3 };
        let Some(pod) = spa::pod::Pod::from_bytes(&format) else {
            return 3;
        };
        if let Err(e) = recorder.connect(
            spa::utils::Direction::Input,
            None,
            pw::stream::StreamFlags::AUTOCONNECT | pw::stream::StreamFlags::MAP_BUFFERS,
            &mut [pod],
        ) {
            log(format_args!("couldn't start the recorder: {e}"));
            return 3;
        }

        // Exit with the parent: stdin is a pipe from it, which closes when
        // it goes; a parent that changes means it went too.
        let _stdin = main.loop_().add_io(
            std::io::stdin(),
            spa::support::system::IoFlags::IN | spa::support::system::IoFlags::HUP,
            {
                let quit = quit.clone();
                move |stdin| {
                    let mut buf = [0u8; 64];
                    // SAFETY: reads into a local buffer from our own stdin.
                    let n = unsafe {
                        libc::read(stdin.as_raw_fd(), buf.as_mut_ptr().cast(), buf.len())
                    };
                    if n <= 0 {
                        quit(0);
                    }
                }
            },
        );
        let timer = main.loop_().add_timer({
            let quit = quit.clone();
            move |_| {
                if std::os::unix::process::parent_id() != parent {
                    quit(0);
                }
            }
        });
        let _ = timer.update_timer(Some(Duration::from_secs(1)), Some(Duration::from_secs(1)));
        log(format_args!("recording {sink_name} for process {parent}"));
        main.run();
        // Dropping the proxies here, or exiting without, both remove the
        // sink, its links and the recorder: nothing was created to linger.
        drop(sink);
        status.get()
    }

    impl Stream {
        /// Read the stream's properties to tell whether it's Untethered's.
        fn bind(
            &mut self,
            registry: &pw::registry::Registry,
            global: &pw::registry::GlobalObject<&spa::utils::dict::DictRef>,
            graph: &Rc<RefCell<Graph>>,
            core: &pw::core::CoreRc,
            parent: u32,
        ) {
            let Ok(node) = registry.bind::<pw::node::Node, _>(global) else {
                // Unreadable: leave it out rather than risk an echo.
                self.include = Some(false);
                return;
            };
            let id = global.id;
            let graph: Weak<RefCell<Graph>> = Rc::downgrade(graph);
            let core = core.downgrade();
            let listener = node
                .add_listener_local()
                .info(move |info| {
                    let (Some(graph), Some(core)) = (graph.upgrade(), core.upgrade()) else {
                        return;
                    };
                    // Other info events (state changes) carry no
                    // properties, which mustn't read as someone else's.
                    if !info.change_mask().contains(pw::node::NodeChangeMask::PROPS) {
                        return;
                    }
                    let Some(props) = info.props() else { return };
                    let ours = untethered(props.get("application.name"))
                        || props
                            .get("application.process.id")
                            .and_then(|p| p.parse().ok())
                            .is_some_and(|pid| descends(pid, parent, ppid));
                    let mut g = graph.borrow_mut();
                    let Some(stream) = g.streams.get_mut(&id) else {
                        return;
                    };
                    // Once ours, always ours: never linked later.
                    if stream.include == Some(!ours) || stream.include == Some(false) {
                        return;
                    }
                    stream.include = Some(!ours);
                    if ours {
                        log(format_args!(
                            "leaving out {} ({id}): Untethered's",
                            stream.name
                        ));
                    }
                    g.reconcile(&core);
                })
                .register();
            self._node = Some(node);
            self._listener = Some(listener);
        }
    }
}

fn main() {
    #[cfg(target_os = "linux")]
    std::process::exit(linux::run());
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn channels_map_to_the_left_right_or_both() {
        for (output, left, right) in [
            ("MONO", true, true),
            ("FL", true, false),
            ("FR", false, true),
            ("RL", true, false),
            ("SR", false, true),
            ("FC", true, true),
            ("LFE", true, true),
            ("", true, true),
        ] {
            assert_eq!(feeds(output, "FL"), left, "{output} → FL");
            assert_eq!(feeds(output, "FR"), right, "{output} → FR");
        }
    }

    #[test]
    fn untethereds_own_streams_are_left_out() {
        assert!(untethered(Some("Untethered")));
        assert!(untethered(Some("Untethered ringtone")));
        assert!(!untethered(Some("Firefox")));
        assert!(!untethered(None));
        // pacat (7) under Untethered (5), under a shell (3), under init.
        let tree = |pid| match pid {
            7 => Some(5),
            5 => Some(3),
            3 => Some(1),
            9 => Some(3),
            _ => None,
        };
        assert!(descends(7, 5, tree));
        assert!(descends(5, 5, tree));
        assert!(!descends(9, 5, tree));
        assert!(!descends(3, 5, tree));
        assert!(!descends(42, 5, tree));
    }
}
