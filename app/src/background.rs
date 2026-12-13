//! Background process: it lives in the system tray, drives the engine and opens the window when the
//! user asks for it.

use std::io::{BufRead, BufReader};
use std::path::Path;
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use craftshots_core::{Engine, Environment, ImportPhase, Provenance, UiState};
use tray_icon::menu::{Menu, MenuEvent, MenuItem, PredefinedMenuItem};
use tray_icon::{Icon, MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};

use crate::common::{lock, number, open_folder, screenshots};
use crate::protocol::{Message, Request, write_to};
use crate::single_instance::{self, SingleInstance};
use crate::autostart;

type SharedEngine = Arc<Mutex<Engine>>;

/// Pause of the engine thread when there is nothing to do.
const IDLE_PAUSE: Duration = Duration::from_millis(250);
/// Shortest time between two state updates sent to the window.
const SEND_INTERVAL: Duration = Duration::from_millis(120);

pub fn run(hidden: bool) {
    let env = Environment::from_system();
    let config_dir = env.config_dir();
    let Some(instance) = SingleInstance::acquire(&config_dir) else {
        // There is a copy running already: let it show its window.
        single_instance::request_window(&config_dir);
        return;
    };
    autostart::repair();

    let engine: SharedEngine = Arc::new(Mutex::new(Engine::new(env)));
    let window = Arc::new(WindowHost::default());
    let summary = Arc::new(Mutex::new(String::from("CraftShots")));

    {
        let (engine, window, summary) = (engine.clone(), window.clone(), summary.clone());
        std::thread::spawn(move || engine_loop(&engine, &window, &summary));
    }

    // When starting with Windows nothing is shown, unless it still has to be set up.
    let configured = lock(&engine).state().configured;
    if !hidden || !configured {
        window.open(&engine);
    }

    tray_loop(&engine, &window, &summary, &instance);

    window.close();
    lock(&engine).save_all();
}

/// Steps the engine and tells the window when something changes.
fn engine_loop(engine: &SharedEngine, window: &WindowHost, summary: &Mutex<String>) {
    let mut last_sent: Option<Instant> = None;
    let mut pending = true;
    loop {
        let step = lock(engine).step();
        pending |= step.changed;
        if pending && last_sent.is_none_or(|t| t.elapsed() >= SEND_INTERVAL) {
            let state = full_state(engine);
            *lock(summary) = summary_text(&state);
            // While many are being collected it would change with every one of them.
            let settled = state.collecting.is_none();
            window.send(&Message::State(Box::new(state)));
            if settled {
                window.tell_provenance(engine, false);
            }
            last_sent = Some(Instant::now());
            pending = false;
        }
        if !step.busy {
            std::thread::sleep(IDLE_PAUSE);
        }
    }
}

fn full_state(engine: &SharedEngine) -> UiState {
    let mut state = lock(engine).state();
    state.autostart = autostart::enabled();
    state
}

/// Text shown when hovering the tray icon.
fn summary_text(state: &UiState) -> String {
    if !state.configured {
        "CraftShots: choose a folder to get started".to_string()
    } else if let Some(p) = state.collecting {
        format!("CraftShots: collecting {} of {}", number(p.done), number(p.total))
    } else if let Some(t) = state.import.as_ref().filter(|t| t.phase == ImportPhase::Copying) {
        format!("CraftShots: importing {} of {}", number(t.done), number(t.new_count))
    } else if state.error.is_some() {
        "CraftShots: cannot save your screenshots".to_string()
    } else {
        format!("CraftShots: {} in your folder", screenshots(state.in_destination))
    }
}

/// Carries out what the window asks for.
fn apply(engine: &SharedEngine, window: &WindowHost, request: Request) {
    let mut notice = None;
    {
        let mut engine = lock(engine);
        match request {
            Request::SetUp { destination, autostart, find_players } => match engine
                .set_destination(Path::new(&destination))
            {
                Ok(()) => {
                    engine.set_option("find_players", find_players);
                    if let Err(e) = autostart::set(autostart) {
                        notice = Some(format!("Could not change the Windows startup setting: {e}"));
                    }
                }
                Err(e) => notice = Some(e),
            },
            Request::Destination { destination } => {
                if let Err(e) = engine.set_destination(Path::new(&destination)) {
                    notice = Some(e);
                }
            }
            Request::SetOption { name, value } => {
                if name == "autostart" {
                    if let Err(e) = autostart::set(value) {
                        notice = Some(format!("Could not change the Windows startup setting: {e}"));
                    }
                } else {
                    engine.set_option(&name, value);
                }
            }
            Request::Source { id, active } => engine.set_source_active(&id, active),
            Request::Remove { id } => engine.remove_source(&id),
            Request::Add { path } => {
                if let Err(e) = engine.add_manual(Path::new(&path)) {
                    notice = Some(e);
                }
            }
            Request::SyncNow => engine.sync_now(),
            Request::Recount => engine.recount(),
            Request::Check { path } => {
                if let Err(e) = engine.check_folder(Path::new(&path)) {
                    notice = Some(e);
                }
            }
            Request::ConfirmImport => {
                engine.confirm_import();
            }
            Request::CloseImport => engine.close_import(),
        }
    }
    if let Some(text) = notice {
        window.send(&Message::Notice(text));
    }
    window.send(&Message::State(Box::new(full_state(engine))));
    window.tell_provenance(engine, false);
}

// ───────────────────────── the window (child process) ─────────────────────────

struct WindowProcess {
    process: Child,
    input: ChildStdin,
}

/// The window is this same program launched with `--window`. That way the background process loads
/// nothing graphical while the window is closed.
#[derive(Default)]
struct WindowHost {
    child: Mutex<Option<WindowProcess>>,
    /// The last thing the window was told about where each screenshot came from.
    told: Mutex<Option<Provenance>>,
}

impl WindowHost {
    /// Opens the window, or brings it to the front if it was open already.
    fn open(self: &Arc<Self>, engine: &SharedEngine) {
        {
            let mut child = lock(&self.child);
            if let Some(h) = child.as_mut() {
                if matches!(h.process.try_wait(), Ok(None)) {
                    single_instance::yield_foreground(h.process.id());
                    if write_to(&mut h.input, &Message::Focus).is_ok() {
                        return;
                    }
                }
                *child = None;
            }
            let Ok(exe) = std::env::current_exe() else { return };
            let launched = Command::new(exe)
                .arg("--window")
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .stderr(Stdio::null())
                .spawn();
            let Ok(mut process) = launched else { return };
            let (Some(input), Some(output)) = (process.stdin.take(), process.stdout.take()) else {
                let _ = process.kill();
                return;
            };
            single_instance::yield_foreground(process.id());
            let pid = process.id();
            *child = Some(WindowProcess { process, input });

            // A thread reads what this window asks for until it closes.
            let (this, engine) = (self.clone(), engine.clone());
            std::thread::spawn(move || {
                for line in BufReader::new(output).lines() {
                    let Ok(line) = line else { break };
                    if let Ok(request) = serde_json::from_str::<Request>(&line) {
                        apply(&engine, &this, request);
                    }
                }
                this.forget(pid);
            });
        }
        self.send(&Message::State(Box::new(full_state(engine))));
        self.tell_provenance(engine, true);
    }

    /// Tells the window which instance each screenshot came from, if that changed since the last
    /// time or the window is new (`again`).
    fn tell_provenance(&self, engine: &SharedEngine, again: bool) {
        if lock(&self.child).is_none() {
            return;
        }
        let provenance = lock(engine).provenance();
        let mut told = lock(&self.told);
        if again || told.as_ref() != Some(&provenance) {
            self.send(&Message::Provenance(Box::new(provenance.clone())));
            *told = Some(provenance);
        }
    }

    /// Sends a message to the window if it is open.
    fn send(&self, message: &Message) {
        let mut child = lock(&self.child);
        if let Some(h) = child.as_mut() {
            if write_to(&mut h.input, message).is_err() {
                *child = None;
            }
        }
    }

    /// The window with that id was closed.
    fn forget(&self, pid: u32) {
        let mut child = lock(&self.child);
        if let Some(h) = child.as_mut() {
            if h.process.id() == pid {
                let _ = h.process.wait();
                *child = None;
            }
        }
    }

    fn close(&self) {
        if let Some(mut h) = lock(&self.child).take() {
            let _ = h.process.kill();
            let _ = h.process.wait();
        }
    }
}

// ───────────────────────── system tray ─────────────────────────

fn load_tray_icon() -> Option<Icon> {
    #[cfg(windows)]
    {
        use windows_sys::Win32::UI::WindowsAndMessaging::{GetSystemMetrics, SM_CXSMICON, SM_CYSMICON};
        // The icon embedded in the `.exe` has the exact size for every display scale.
        let (width, height) = unsafe { (GetSystemMetrics(SM_CXSMICON), GetSystemMetrics(SM_CYSMICON)) };
        if width > 0 && height > 0 {
            if let Ok(icon) = Icon::from_resource(1, Some((width as u32, height as u32))) {
                return Some(icon);
            }
        }
    }
    Icon::from_rgba(include_bytes!("../icons/icon_32.rgba").to_vec(), 32, 32).ok()
}

/// Creates the tray icon and handles its clicks until the user chooses “Quit”.
#[cfg(windows)]
fn tray_loop(engine: &SharedEngine, window: &Arc<WindowHost>, summary: &Mutex<String>, instance: &SingleInstance) {
    use std::ptr::null_mut;

    use windows_sys::Win32::UI::WindowsAndMessaging::{
        DispatchMessageW, GetMessageW, MSG, SetTimer, TranslateMessage, WM_TIMER,
    };

    let menu = Menu::new();
    let _ = menu.append_items(&[
        &MenuItem::with_id("window", "Open CraftShots", true, None),
        &MenuItem::with_id("folder", "Open screenshots folder", true, None),
        &PredefinedMenuItem::separator(),
        &MenuItem::with_id("quit", "Quit", true, None),
    ]);
    let mut builder =
        TrayIconBuilder::new().with_menu(Box::new(menu)).with_tooltip("CraftShots").with_menu_on_left_click(false);
    if let Some(icon) = load_tray_icon() {
        builder = builder.with_icon(icon);
    }
    let tray = builder.build().ok();
    if tray.is_none() {
        // Without a tray icon, the window is the only way to see the app.
        window.open(engine);
    }

    let mut current_text = String::new();
    let mut message: MSG = unsafe { std::mem::zeroed() };
    unsafe { SetTimer(null_mut(), 0, 400, None) };
    loop {
        if unsafe { GetMessageW(&mut message, null_mut(), 0, 0) } <= 0 {
            break;
        }
        if message.message == WM_TIMER && message.hwnd.is_null() {
            if instance.window_requested() {
                window.open(engine);
            }
            let text = lock(summary).clone();
            if text != current_text {
                if let Some(b) = &tray {
                    let _ = b.set_tooltip(Some(&text));
                }
                current_text = text;
            }
        } else {
            unsafe {
                TranslateMessage(&message);
                DispatchMessageW(&message);
            }
        }

        let mut quit = false;
        while let Ok(event) = MenuEvent::receiver().try_recv() {
            match event.id.0.as_str() {
                "window" => window.open(engine),
                "folder" => {
                    let destination = lock(engine).destination().map(Path::to_path_buf);
                    match destination {
                        Some(d) => open_folder(&d),
                        None => window.open(engine),
                    }
                }
                "quit" => quit = true,
                _ => {}
            }
        }
        while let Ok(event) = TrayIconEvent::receiver().try_recv() {
            if let TrayIconEvent::Click { button: MouseButton::Left, button_state: MouseButtonState::Up, .. } = event {
                window.open(engine);
            }
        }
        if quit {
            break;
        }
    }
}

#[cfg(not(windows))]
fn tray_loop(_: &SharedEngine, _: &Arc<WindowHost>, _: &Mutex<String>, _: &SingleInstance) {
    compile_error!("The CraftShots system tray is only implemented for Windows.");
}
