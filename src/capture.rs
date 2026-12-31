//! Window capture: the ScreenCast portal picks a window, PipeWire delivers one
//! buffer per redraw. Only the buffer timestamps are used.

use std::cell::{Cell, RefCell};
use std::os::fd::OwnedFd;
use std::rc::Rc;

use anyhow::{Context as _, Result};
use ashpd::desktop::{
    Session,
    screencast::{CursorMode, Screencast, SelectSourcesOptions, SourceType},
};
use pipewire as pw;
use pw::spa;
use spa::buffer::meta::{MetaHeader, MetaHeaderFlags};
use spa::param::ParamType;
use spa::param::format::{FormatProperties, MediaSubtype, MediaType};
use spa::param::video::{VideoFormat, VideoInfoRaw};
use spa::pod::{Object, Pod, Property, PropertyFlags, Value, object, property};
use spa::utils::{Choice, ChoiceEnum, ChoiceFlags, Fraction, Id, Rectangle, SpaTypes};

/// An open portal session. Dropping it stops the screen cast.
pub struct Portal {
    proxy: Screencast,
    session: Session<Screencast>,
    pub node_id: u32,
}

impl Portal {
    /// Show the system window picker. `Ok(None)` means the user cancelled.
    pub async fn pick_window() -> Result<Option<Self>> {
        let proxy = Screencast::new().await.context("no ScreenCast portal")?;
        let session = proxy.create_session(Default::default()).await?;
        proxy
            .select_sources(
                &session,
                SelectSourcesOptions::default()
                    .set_cursor_mode(CursorMode::HIDDEN)
                    .set_sources(SourceType::WINDOW)
                    .set_multiple(false),
            )
            .await?
            .response()?;
        let streams = match proxy
            .start(&session, None, Default::default())
            .await?
            .response()
        {
            Ok(streams) => streams,
            Err(ashpd::Error::Response(ashpd::desktop::ResponseError::Cancelled)) => {
                return Ok(None);
            }
            Err(e) => return Err(e.into()),
        };
        let node_id = streams
            .streams()
            .first()
            .context("portal returned no stream")?
            .pipe_wire_node_id();
        Ok(Some(Self {
            proxy,
            session,
            node_id,
        }))
    }

    pub async fn pipewire_fd(&self) -> Result<OwnedFd> {
        Ok(self
            .proxy
            .open_pipe_wire_remote(&self.session, Default::default())
            .await?)
    }
}

#[derive(Debug, Clone)]
pub enum Event {
    /// Negotiated stream format.
    Format {
        width: u32,
        height: u32,
        max_framerate: (u32, u32),
        dmabuf: bool,
    },
    /// A new window frame.
    Frame { pts_ns: u64, seq: u64 },
    /// A buffer without a usable new frame.
    Skipped,
}

/// Stops a running capture from another thread.
pub struct Stop;

pub type StopSender = pw::channel::Sender<Stop>;

pub fn stop_channel() -> (StopSender, pw::channel::Receiver<Stop>) {
    pw::channel::channel()
}

struct State {
    info: VideoInfoRaw,
    first: bool,
    negotiated: Rc<Cell<bool>>,
    dmabuf: bool,
    handler: Box<dyn FnMut(Event)>,
}

const FORMATS: [(VideoFormat, u32); 4] = [
    (VideoFormat::BGRx, fourcc(b"XR24")),
    (VideoFormat::BGRA, fourcc(b"AR24")),
    (VideoFormat::RGBx, fourcc(b"XB24")),
    (VideoFormat::RGBA, fourcc(b"AB24")),
];

const fn fourcc(c: &[u8; 4]) -> u32 {
    u32::from_le_bytes(*c)
}

/// Consume the stream until stopped or until the window goes away. `fd` is the
/// portal's PipeWire connection; without one the session's own daemon is used.
///
/// `max_fps` of 0 disables Mutter's throttling; its default cap is 60.
pub fn run(
    fd: Option<OwnedFd>,
    node_id: u32,
    max_fps: u32,
    stop: pw::channel::Receiver<Stop>,
    handler: impl FnMut(Event) + 'static,
) -> Result<()> {
    pw::init();
    let mainloop = pw::main_loop::MainLoopRc::new(None)?;
    let context = pw::context::ContextRc::new(&mainloop, None)?;
    let core = match fd {
        Some(fd) => context.connect_fd_rc(fd, None)?,
        None => context.connect_rc(None)?,
    };

    let loop_ = mainloop.clone();
    let _stop = stop.attach(mainloop.loop_(), move |_| loop_.quit());

    let stream = pw::stream::StreamRc::new(
        core,
        "kmit",
        pw::properties::properties! {
            *pw::keys::MEDIA_TYPE => "Video",
            *pw::keys::MEDIA_CATEGORY => "Capture",
            *pw::keys::MEDIA_ROLE => "Screen",
        },
    )?;

    let error = Rc::new(RefCell::new(None::<String>));
    let negotiated = Rc::new(Cell::new(false));
    let state = State {
        info: VideoInfoRaw::default(),
        first: true,
        negotiated: negotiated.clone(),
        dmabuf: false,
        handler: Box::new(handler),
    };

    let loop_state = mainloop.clone();
    let loop_error = error.clone();
    let _listener = stream
        .add_local_listener_with_user_data(state)
        .state_changed(move |_, _, old, new| match new {
            pw::stream::StreamState::Error(e) => {
                *loop_error.borrow_mut() = Some(e);
                loop_state.quit();
            }
            pw::stream::StreamState::Unconnected if old != pw::stream::StreamState::Unconnected => {
                loop_state.quit()
            }
            _ => {}
        })
        .param_changed(|stream, state, id, param| {
            let Some(param) = param else { return };
            if id != ParamType::Format.as_raw() || state.info.parse(param).is_err() {
                return;
            }
            // A still unfixated modifier list is followed by a second call.
            let modifier = param
                .as_object()
                .ok()
                .and_then(|o| o.find_prop(Id(FormatProperties::VideoModifier.as_raw())));
            if modifier.is_some_and(|p| p.flags().contains(spa::pod::PodPropFlags::DONT_FIXATE)) {
                return;
            }
            state.dmabuf = modifier.is_some();
            state.negotiated.set(true);
            let size = state.info.size();
            let max = state.info.max_framerate();
            (state.handler)(Event::Format {
                width: size.width,
                height: size.height,
                max_framerate: (max.num, max.denom),
                dmabuf: state.dmabuf,
            });
            let params = [buffers_param(state.dmabuf), header_meta_param()];
            let mut pods: Vec<&Pod> = params.iter().filter_map(|p| Pod::from_bytes(p)).collect();
            if let Err(e) = stream.update_params(&mut pods) {
                eprintln!("kmit: could not set buffer parameters: {e}");
            }
        })
        .process(|stream, state| {
            // Drain everything queued; dropping a buffer returns it at once.
            while let Some(mut buffer) = stream.dequeue_buffer() {
                let header = buffer
                    .find_meta::<MetaHeader>()
                    .map(|h| (h.pts(), h.seq(), h.flags()));
                let usable = buffer.datas_mut().first().is_some_and(|d| {
                    let chunk = d.chunk();
                    chunk.size() > 0 && !chunk.flags().contains(spa::buffer::ChunkFlags::CORRUPTED)
                });
                let event = match header {
                    Some((pts, seq, flags))
                        if usable && pts > 0 && !flags.contains(MetaHeaderFlags::CORRUPTED) =>
                    {
                        // The first buffer is the picture at connect time.
                        if std::mem::take(&mut state.first) {
                            Event::Skipped
                        } else {
                            Event::Frame {
                                pts_ns: pts as u64,
                                seq,
                            }
                        }
                    }
                    _ => Event::Skipped,
                };
                (state.handler)(event);
            }
        })
        .register()?;

    let mut params: Vec<Vec<u8>> = FORMATS
        .iter()
        .map(|&(format, fourcc)| {
            format_param(format, Some(crate::dmabuf::modifiers(fourcc)), max_fps)
        })
        .collect();
    // Shared memory fallback, offered last.
    params.extend(FORMATS.iter().map(|&(f, _)| format_param(f, None, max_fps)));
    let mut pods: Vec<&Pod> = params.iter().filter_map(|p| Pod::from_bytes(p)).collect();

    stream.connect(
        spa::utils::Direction::Input,
        Some(node_id),
        pw::stream::StreamFlags::AUTOCONNECT | pw::stream::StreamFlags::DONT_RECONNECT,
        &mut pods,
    )?;
    mainloop.run();

    let error = error.borrow_mut().take();
    // Once a stream has run, an error means the window is gone (PipeWire says
    // "target not found"), which is a normal way to finish.
    match error {
        Some(e) if !negotiated.get() => anyhow::bail!("PipeWire stream: {e}"),
        _ => Ok(()),
    }
}

fn serialize(object: Object) -> Vec<u8> {
    spa::pod::serialize::PodSerializer::serialize(
        std::io::Cursor::new(Vec::new()),
        &Value::Object(object),
    )
    .expect("serializing to memory cannot fail")
    .0
    .into_inner()
}

fn format_param(format: VideoFormat, modifiers: Option<Vec<u64>>, max_fps: u32) -> Vec<u8> {
    let mut obj = object!(
        SpaTypes::ObjectParamFormat,
        ParamType::EnumFormat,
        property!(FormatProperties::MediaType, Id, MediaType::Video),
        property!(FormatProperties::MediaSubtype, Id, MediaSubtype::Raw),
        property!(FormatProperties::VideoFormat, Id, format),
        property!(
            FormatProperties::VideoSize,
            Choice,
            Range,
            Rectangle,
            Rectangle {
                width: 1920,
                height: 1080
            },
            Rectangle {
                width: 1,
                height: 1
            },
            Rectangle {
                width: 16384,
                height: 16384
            }
        ),
        property!(
            FormatProperties::VideoFramerate,
            Choice,
            Range,
            Fraction,
            Fraction { num: 0, denom: 1 },
            Fraction { num: 0, denom: 1 },
            Fraction {
                num: 1000,
                denom: 1
            }
        ),
        property!(
            FormatProperties::VideoMaxFramerate,
            Fraction,
            Fraction {
                num: max_fps,
                denom: 1
            }
        ),
    );
    if let Some(mods) = modifiers {
        let mods: Vec<i64> = mods.into_iter().map(|m| m as i64).collect();
        obj.properties.push(Property {
            key: FormatProperties::VideoModifier.as_raw(),
            flags: PropertyFlags::from_bits_retain(
                spa::sys::SPA_POD_PROP_FLAG_MANDATORY | spa::sys::SPA_POD_PROP_FLAG_DONT_FIXATE,
            ),
            value: Value::Choice(spa::pod::ChoiceValue::Long(Choice(
                ChoiceFlags::empty(),
                ChoiceEnum::Enum {
                    default: mods[0],
                    alternatives: mods,
                },
            ))),
        });
    }
    serialize(obj)
}

fn buffers_param(dmabuf: bool) -> Vec<u8> {
    let types = if dmabuf {
        1 << spa::sys::SPA_DATA_DmaBuf
    } else {
        (1 << spa::sys::SPA_DATA_MemFd) | (1 << spa::sys::SPA_DATA_MemPtr)
    };
    serialize(Object {
        type_: spa::sys::SPA_TYPE_OBJECT_ParamBuffers,
        id: spa::sys::SPA_PARAM_Buffers,
        properties: vec![
            Property::new(
                spa::sys::SPA_PARAM_BUFFERS_buffers,
                Value::Choice(spa::pod::ChoiceValue::Int(Choice(
                    ChoiceFlags::empty(),
                    ChoiceEnum::Range {
                        default: 8,
                        min: 2,
                        max: 16,
                    },
                ))),
            ),
            Property::new(
                spa::sys::SPA_PARAM_BUFFERS_dataType,
                Value::Choice(spa::pod::ChoiceValue::Int(Choice(
                    ChoiceFlags::empty(),
                    ChoiceEnum::Flags {
                        default: types,
                        flags: vec![types],
                    },
                ))),
            ),
        ],
    })
}

fn header_meta_param() -> Vec<u8> {
    serialize(Object {
        type_: spa::sys::SPA_TYPE_OBJECT_ParamMeta,
        id: spa::sys::SPA_PARAM_Meta,
        properties: vec![
            Property::new(
                spa::sys::SPA_PARAM_META_type,
                Value::Id(Id(spa::sys::SPA_META_Header)),
            ),
            Property::new(
                spa::sys::SPA_PARAM_META_size,
                Value::Int(std::mem::size_of::<spa::sys::spa_meta_header>() as i32),
            ),
        ],
    })
}
