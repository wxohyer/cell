//! Browser transport and control adapter. All VM, input and rendering live in PlayerShell.
use crate::{
    prepare::ExecutionPolicy,
    shell::{PlayerShell, WebCommand},
};
use cell_player::{audio_device::SharedAudioDevice, prepared::PreparedPlayerInput};
use std::{cell::RefCell, collections::VecDeque, sync::Arc};
use wasm_bindgen::{JsCast, prelude::*};
use wasm_bindgen_futures::{JsFuture, future_to_promise};

/// First Web version holds one bounded immutable package while using the shared synchronous reader.
pub const MAX_PACKAGE_BYTES: u32 = 64 * 1024 * 1024;
struct Candidate {
    generation: u64,
    input: Arc<PreparedPlayerInput>,
    registry: eui::WidgetFactoryRegistry,
    context: cell_storage::OperationContext,
}
#[derive(Default)]
struct State {
    generation: u64,
    owner: u64,
    disposed: bool,
    activation_pending: bool,
    control_revision: u64,
    commands: VecDeque<WebCommand>,
    candidate: Option<Candidate>,
    abort: Option<web_sys::AbortController>,
    cancellation: Option<cell_storage::CancellationToken>,
    wake: Option<eui_winit::HostWaker>,
    audio: Option<SharedAudioDevice>,
    host: Option<eui_winit::WebHostHandle>,
    stage: String,
}
thread_local! { static STATE: RefCell<State> = RefCell::new(State::default()); }

#[wasm_bindgen(module = "/web/bridge.js")]
extern "C" {
    #[wasm_bindgen(catch, js_name = readPackageUrl)]
    fn read_package_url(
        url: &str,
        signal: &web_sys::AbortSignal,
        limit: u32,
        generation: f64,
    ) -> Result<js_sys::Promise, JsValue>;
    #[wasm_bindgen(catch, js_name = readPackageFile)]
    fn read_package_file(
        file: &web_sys::File,
        signal: &web_sys::AbortSignal,
        limit: u32,
        generation: f64,
    ) -> Result<js_sys::Promise, JsValue>;
    #[wasm_bindgen(js_name = installFactory)]
    fn install_factory(factory: &js_sys::Function);
    #[wasm_bindgen(js_name = reportStatus)]
    fn report_status(stage: &str, message: &str, generation: f64);
    #[wasm_bindgen(js_name = nextTurn)]
    fn next_turn() -> js_sys::Promise;
}
fn error(message: impl AsRef<str>) -> JsValue {
    js_sys::Error::new(message.as_ref()).into()
}
fn status(stage: &str, message: &str, generation: u64) {
    let accepted = STATE.with(|slot| {
        let mut state = slot.borrow_mut();
        if state.generation == generation {
            state.stage = stage.into();
            true
        } else {
            false
        }
    });
    if accepted {
        report_status(stage, message, generation as f64);
    }
}
fn enqueue(command: WebCommand) -> Result<(), JsValue> {
    let wake = STATE.with(|slot| {
        let mut state = slot.borrow_mut();
        // Last requested pause gate wins before service; no replay of obsolete controls.
        if matches!(&command, WebCommand::SetPaused { .. }) {
            state
                .commands
                .retain(|queued| !matches!(queued, WebCommand::SetPaused { .. }));
        }
        if state.commands.len() >= 16 {
            return Err(error("播放器控制队列已满"));
        }
        state.commands.push_back(command);
        Ok(state.wake.clone())
    })?;
    if let Some(wake) = wake {
        wake();
    }
    Ok(())
}
pub(crate) fn take_commands() -> Vec<WebCommand> {
    STATE.with(|slot| slot.borrow_mut().commands.drain(..).collect())
}
pub(crate) fn set_host_waker(wake: eui_winit::HostWaker) {
    let pending = STATE.with(|slot| {
        let mut state = slot.borrow_mut();
        state.wake = Some(wake.clone());
        !state.commands.is_empty()
    });
    if pending {
        wake();
    }
}
pub(crate) fn attach_audio(audio: SharedAudioDevice) {
    STATE.with(|slot| slot.borrow_mut().audio = Some(audio));
}
/// Shell reports actual control completion; a queued request is not running success.
pub(crate) fn report_shell_state(generation: u64, stage: &str, error: Option<&str>) {
    let current = STATE.with(|slot| slot.borrow().generation == generation);
    if current {
        status(
            stage,
            error.unwrap_or(match stage {
                "running" => "课件正在运行",
                "paused" => "课件已暂停",
                "stopped" => "课件已停止",
                "disposed" => "播放器已销毁",
                _ => "播放器状态已更新",
            }),
            generation,
        );
    }
}
fn current(generation: u64) -> Result<(), JsValue> {
    STATE.with(|slot| {
        let state = slot.borrow();
        if !state.disposed && state.generation == generation {
            Ok(())
        } else {
            Err(error("加载已取消或播放器已销毁"))
        }
    })
}
fn invalidate(dispose: bool) -> Result<u64, JsValue> {
    STATE.with(|slot| {
        let mut state = slot.borrow_mut();
        if state.disposed {
            return Err(error("播放器已销毁，请重新加载页面"));
        }
        if let Some(abort) = state.abort.take() {
            abort.abort();
        }
        if let Some(cancel) = state.cancellation.take() {
            cancel.cancel();
        }
        state.candidate = None;
        state.activation_pending = false;
        state.commands.clear();
        state.generation = state
            .generation
            .checked_add(1)
            .ok_or_else(|| error("播放器代次耗尽"))?;
        state.disposed = dispose;
        Ok(state.generation)
    })
}
async fn prepare(
    bytes: js_sys::Uint8Array,
    generation: u64,
    context: cell_storage::OperationContext,
) -> Result<(), JsValue> {
    current(generation)?;
    if bytes.length() == 0 || bytes.length() > MAX_PACKAGE_BYTES {
        return Err(error("发布文件为空或超过64 MiB限制"));
    }
    status("preparing", "正在核验发布文件并准备运行资源…", generation);
    // One owned byte image, never a second domain decoder or per-platform resource cache.
    let bytes = bytes.to_vec();
    let reader = cell_release::ReleaseReader::open(
        cell_release::SliceSource(&bytes),
        0,
        bytes.len() as u64,
        cell_release::ReaderLimits::default(),
        &context,
    )
    .map_err(|e| error(e.to_string()))?;
    let package = crate::package::load_with_context(
        reader,
        "web.raster",
        &crate::shell::capabilities(),
        context.clone(),
    )
    .map_err(error)?;
    let mut registry = eui::WidgetFactoryRegistry::new();
    eui_components::register_declarative_factories(&mut registry)
        .map_err(|e| error(e.to_string()))?;
    let input = package
        .prepare_player_with_context(
            &registry,
            ExecutionPolicy {
                allow_external_functions: true,
            },
            &context,
        )
        .await
        .map_err(error)?;
    current(generation)?;
    STATE.with(|slot| {
        let mut state = slot.borrow_mut();
        state.candidate = Some(Candidate {
            generation,
            input,
            registry,
            context,
        });
        state.abort = None;
    });
    enqueue(WebCommand::Ready { generation })?;
    status(
        "ready",
        "课件已准备好，请点击“开始运行”以启用声音。",
        generation,
    );
    Ok(())
}

/// One player owns the page's shared winit Host. Embed this page in an iframe for isolation.
#[wasm_bindgen]
pub struct CellPlayer {
    owner: u64,
}
#[wasm_bindgen]
impl CellPlayer {
    pub fn create(canvas: web_sys::HtmlCanvasElement) -> Result<CellPlayer, JsValue> {
        let owner = STATE.with(|slot| {
            let mut state = slot.borrow_mut();
            if state.host.as_ref().is_some_and(|host| !host.is_closed()) {
                return Err(error(
                    "当前页面已有播放器，先等待dispose完成；多播放器请使用独立iframe",
                ));
            }
            state.host = None;
            let owner = state
                .owner
                .checked_add(1)
                .ok_or_else(|| error("播放器身份耗尽"))?;
            state.owner = owner;
            state.generation = state
                .generation
                .checked_add(1)
                .ok_or_else(|| error("播放器代次耗尽"))?;
            state.disposed = false;
            state.stage = "idle".into();
            state.commands.clear();
            state.audio = None;
            state.wake = None;
            Ok(owner)
        })?;
        let host = eui_winit::run_web_app::<PlayerShell>(
            eui_winit::WindowSpec::new("Cell Web", (1280, 800)).with_min_size(320, 240),
            canvas,
        )
        .map_err(|e| error(e.to_string()))?;
        STATE.with(|slot| slot.borrow_mut().host = Some(host));
        Ok(CellPlayer { owner })
    }
    #[wasm_bindgen(js_name = loadUrl)]
    pub fn load_url(&self, url: String) -> Result<js_sys::Promise, JsValue> {
        self.active()?;
        let generation = invalidate(false)?;
        let abort = web_sys::AbortController::new()?;
        let context = cell_storage::OperationContext::default();
        STATE.with(|slot| {
            let mut state = slot.borrow_mut();
            state.abort = Some(abort.clone());
            state.cancellation = Some(context.cancellation.clone());
        });
        enqueue(WebCommand::Begin { generation })?;
        status("loading", "正在下载发布文件…", generation);
        let promise = read_package_url(&url, &abort.signal(), MAX_PACKAGE_BYTES, generation as f64);
        Ok(load_future(promise, generation, context))
    }
    #[wasm_bindgen(js_name = loadFile)]
    pub fn load_file(&self, file: web_sys::File) -> Result<js_sys::Promise, JsValue> {
        self.active()?;
        let generation = invalidate(false)?;
        let abort = web_sys::AbortController::new()?;
        let context = cell_storage::OperationContext::default();
        STATE.with(|slot| {
            let mut state = slot.borrow_mut();
            state.abort = Some(abort.clone());
            state.cancellation = Some(context.cancellation.clone());
        });
        enqueue(WebCommand::Begin { generation })?;
        status("loading", "正在读取发布文件…", generation);
        Ok(load_future(
            read_package_file(&file, &abort.signal(), MAX_PACKAGE_BYTES, generation as f64),
            generation,
            context,
        ))
    }
    /// Request resume synchronously, then await the existing backend's actual device status.
    pub fn start(&self) -> Result<js_sys::Promise, JsValue> {
        self.active()?;
        let (audio, generation) = STATE.with(|slot| {
            let state = slot.borrow();
            if state.candidate.is_none() || state.stage != "ready" || state.activation_pending {
                return Err(error("请先加载并准备课件，或等待当前启动完成"));
            }
            Ok((
                state
                    .audio
                    .clone()
                    .ok_or_else(|| error("浏览器Host尚未就绪"))?,
                state.generation,
            ))
        })?;
        audio.borrow_mut().unlock().map_err(error)?;
        drop(audio);
        STATE.with(|slot| slot.borrow_mut().activation_pending = true);
        status("activating", "正在启用声音…", generation);
        Ok(future_to_promise(async move {
            if let Err(failure) = wait_audio(generation).await {
                if current(generation).is_ok() {
                    STATE.with(|slot| slot.borrow_mut().activation_pending = false);
                    status("ready", "声音尚未激活，请再次点击“开始运行”。", generation);
                }
                return Err(failure);
            }
            let candidate = STATE
                .with(|slot| slot.borrow_mut().candidate.take())
                .ok_or_else(|| error("课件候选已失效"))?;
            status("starting", "正在启动课件…", candidate.generation);
            enqueue(WebCommand::Install {
                generation: candidate.generation,
                input: candidate.input,
                registry: candidate.registry,
                context: candidate.context,
            })?;
            wait_stage(generation, "running").await?;
            Ok(JsValue::UNDEFINED)
        }))
    }
    pub fn pause(&self) -> Result<(), JsValue> {
        self.set_paused(true)
    }
    pub fn resume(&self) -> Result<js_sys::Promise, JsValue> {
        self.can_set_paused()?;
        let (audio, generation) = STATE.with(|slot| {
            let state = slot.borrow();
            Ok::<_, JsValue>((
                state
                    .audio
                    .clone()
                    .ok_or_else(|| error("浏览器Host尚未就绪"))?,
                state.generation,
            ))
        })?;
        audio.borrow_mut().unlock().map_err(error)?;
        drop(audio);
        let revision = self.next_control_revision()?;
        Ok(future_to_promise(async move {
            wait_audio(generation).await?;
            if STATE.with(|slot| slot.borrow().control_revision != revision) {
                return Err(error("继续请求已被后续控制取代"));
            }
            enqueue(WebCommand::SetPaused {
                generation,
                paused: false,
            })?;
            Ok(JsValue::UNDEFINED)
        }))
    }
    pub fn stop(&self) -> Result<js_sys::Promise, JsValue> {
        self.active()?;
        let generation = invalidate(false)?;
        enqueue(WebCommand::Stop { generation })?;
        status("stopping", "正在停止课件…", generation);
        let owner = self.owner;
        Ok(future_to_promise(async move {
            let start = js_sys::Date::now();
            loop {
                let stage = STATE.with(|slot| {
                    let state = slot.borrow();
                    if state.owner != owner || state.generation != generation {
                        None
                    } else {
                        Some(state.stage.clone())
                    }
                });
                match stage.as_deref() {
                    Some("stopped") => return Ok(JsValue::UNDEFINED),
                    None => return Err(error("停止请求已被新操作取代")),
                    _ => {}
                }
                if js_sys::Date::now() - start > 10000. {
                    return Err(error("等待停止回执超时"));
                }
                JsFuture::from(next_turn()).await?;
            }
        }))
    }
    pub fn dispose(&self) -> Result<js_sys::Promise, JsValue> {
        self.active()?;
        let generation = invalidate(true)?;
        let owner = self.owner;
        enqueue(WebCommand::Dispose { generation })?;
        // The platform close gate invokes the sole shell's Stop even if the
        // control queue cannot run (for example a failed GPU initialization).
        let closing_host = STATE.with(|slot| slot.borrow().host.clone());
        if let Some(host) = &closing_host {
            host.dispose();
        }
        Ok(future_to_promise(async move {
            loop {
                if closing_host.as_ref().is_none_or(|host| host.is_closed()) {
                    break;
                }
                JsFuture::from(next_turn()).await?;
            }
            STATE.with(|slot| {
                let mut state = slot.borrow_mut();
                if state.owner == owner {
                    state.host = None;
                    state.audio = None;
                    state.wake = None;
                    state.commands.clear();
                }
            });
            status("disposed", "播放器已销毁", generation);
            Ok(JsValue::UNDEFINED)
        }))
    }
    pub fn state(&self) -> String {
        STATE.with(|slot| {
            let state = slot.borrow();
            if state.owner == self.owner {
                state.stage.clone()
            } else {
                "disposed".into()
            }
        })
    }
}
impl CellPlayer {
    fn active(&self) -> Result<(), JsValue> {
        STATE.with(|slot| {
            let state = slot.borrow();
            if state.owner == self.owner && !state.disposed {
                Ok(())
            } else {
                Err(error("播放器已销毁或属于旧实例"))
            }
        })
    }
    fn can_set_paused(&self) -> Result<(), JsValue> {
        self.active()?;
        STATE.with(|slot| {
            if matches!(slot.borrow().stage.as_str(), "running" | "paused") {
                Ok(())
            } else {
                Err(error("当前没有可暂停或继续的运行"))
            }
        })
    }
    fn next_control_revision(&self) -> Result<u64, JsValue> {
        STATE.with(|slot| {
            let mut state = slot.borrow_mut();
            state.control_revision = state
                .control_revision
                .checked_add(1)
                .ok_or_else(|| error("控制代次耗尽"))?;
            Ok(state.control_revision)
        })
    }
    fn set_paused(&self, paused: bool) -> Result<(), JsValue> {
        self.can_set_paused()?;
        self.next_control_revision()?;
        let generation = STATE.with(|slot| slot.borrow().generation);
        enqueue(WebCommand::SetPaused { generation, paused })
    }
}
async fn wait_stage(generation: u64, expected: &str) -> Result<(), JsValue> {
    let started = web_time::Instant::now();
    loop {
        current(generation)?;
        let stage = STATE.with(|slot| slot.borrow().stage.clone());
        if stage == expected {
            return Ok(());
        }
        if matches!(stage.as_str(), "error" | "failed") {
            return Err(error("共享运行层拒绝启动，请检查页面错误信息"));
        }
        if started.elapsed().as_secs() >= 10 {
            return Err(error("等待共享运行层启动回执超时"));
        }
        JsFuture::from(next_turn()).await?;
    }
}
async fn wait_audio(generation: u64) -> Result<(), JsValue> {
    let started = web_time::Instant::now();
    loop {
        current(generation)?;
        let ready = STATE.with(|slot| {
            let state = slot.borrow();
            let device = state
                .audio
                .as_ref()
                .ok_or_else(|| error("浏览器Host尚未就绪"))?;
            device.borrow_mut().activation_ready().map_err(error)
        })?;
        if ready {
            return Ok(());
        }
        if started.elapsed().as_secs_f32() > 2. {
            return Err(error("浏览器尚未允许播放声音，请通过真实点击重试"));
        }
        JsFuture::from(next_turn()).await?;
    }
}
fn load_future(
    promise: Result<js_sys::Promise, JsValue>,
    generation: u64,
    context: cell_storage::OperationContext,
) -> js_sys::Promise {
    future_to_promise(async move {
        let result = async {
            let bytes = JsFuture::from(promise?)
                .await?
                .dyn_into::<js_sys::Uint8Array>()?;
            prepare(bytes, generation, context).await
        }
        .await;
        if let Err(ref failure) = result {
            if current(generation).is_ok() {
                let message = js_sys::JsString::from(failure.clone())
                    .as_string()
                    .unwrap_or_else(|| "发布文件加载失败".into());
                let _ = enqueue(WebCommand::Failed {
                    generation,
                    message: message.clone(),
                });
                status("error", &message, generation);
            }
        }
        result.map(|()| JsValue::UNDEFINED)
    })
}
pub fn run() -> anyhow::Result<()> {
    run_inner().map_err(|value| anyhow::anyhow!("Cell Web启动失败: {value:?}"))
}
fn run_inner() -> Result<(), JsValue> {
    let factory = Closure::<dyn FnMut(web_sys::HtmlCanvasElement) -> Result<JsValue, JsValue>>::new(
        |canvas| CellPlayer::create(canvas).map(JsValue::from),
    );
    install_factory(factory.as_ref().unchecked_ref());
    // One process-wide factory listener; individual Host listeners are disposed by the host.
    factory.forget();
    Ok(())
}
