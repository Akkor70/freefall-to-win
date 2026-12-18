//! The windows: an icon in the notification area, the task window, the
//! consent dialog. Windows only; every decision lives in the OS-neutral
//! modules ([`crate::settings`], [`crate::hotkey`], [`crate::task`]).
//!
//! Threads: the UI thread owns every window. A task runs on a worker thread
//! (`run_session` blocks until the task ends) and hands its lines back
//! through a channel, waking the UI thread with a posted message. The Stop
//! button sets a flag the session reads as Esc pressed twice.

use std::cell::RefCell;
use std::ffi::c_void;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex};

use freefall_client_core::consent::{self, Gate};
use freefall_client_core::protocol::DEFAULT_BRAIN_URL;
use freefall_windows::brain::{self, StartedBrain};
use windows::Win32::Foundation::{HINSTANCE, HWND, LPARAM, LRESULT, POINT, WPARAM};
use windows::Win32::Graphics::Gdi::{COLOR_WINDOW, DEFAULT_GUI_FONT, GetStockObject, HBRUSH};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Controls::{EM_REPLACESEL, EM_SETSEL};
use windows::Win32::UI::HiDpi::{DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetProcessDpiAwarenessContext};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    EnableWindow, HOT_KEY_MODIFIERS, RegisterHotKey, SetFocus, UnregisterHotKey,
};
use windows::Win32::UI::Shell::{
    NIF_ICON, NIF_MESSAGE, NIF_TIP, NIM_ADD, NIM_DELETE, NOTIFYICONDATAW, Shell_NotifyIconW,
};
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{PCWSTR, w};

use crate::settings::{self, MODES, Settings};
use crate::{hotkey, keys, task};

mod creds;

const WM_TRAY: u32 = WM_APP + 1;
const WM_WAKE: u32 = WM_APP + 2;
const HOTKEY_ID: i32 = 1;

const ID_TEXT: usize = 101;
const ID_MODE: usize = 102;
const ID_APP: usize = 103;
const ID_RUN: usize = 104;
const ID_STOP: usize = 105;
const ID_LOG: usize = 106;
const ID_STATUS: usize = 107;
const ID_PROVIDER: usize = 108;
const ID_KEY: usize = 109;
const ID_SAVE_KEY: usize = 110;
const MENU_OPEN: usize = 201;
const MENU_QUIT: usize = 202;

const WIDTH: i32 = 460;
const HEIGHT: i32 = 456;

/// What the worker thread hands the UI thread.
enum Msg {
    Status(String),
    Line(String),
    Finished(String),
}

/// The brain the app started (or found), kept across tasks so each task
/// does not wait for a new one. Dropping it stops a brain the app started.
#[derive(Default)]
struct Brain {
    url: Option<String>,
    token: Option<String>,
    started: Option<StartedBrain>,
}

struct App {
    window: HWND,
    text: HWND,
    mode: HWND,
    app_box: HWND,
    provider: HWND,
    key: HWND,
    run: HWND,
    stop_button: HWND,
    log: HWND,
    status: HWND,
    settings: Settings,
    settings_path: Option<PathBuf>,
    tx: Sender<Msg>,
    rx: Receiver<Msg>,
    stop: Arc<AtomicBool>,
    running: bool,
    brain: Arc<Mutex<Brain>>,
    tray: NOTIFYICONDATAW,
}

thread_local! {
    static APP: RefCell<Option<App>> = const { RefCell::new(None) };
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(Some(0)).collect()
}

/// A window handle the worker thread can carry (HWND is not Send).
#[derive(Clone, Copy)]
struct Handle(isize);

impl Handle {
    fn hwnd(self) -> HWND {
        HWND(self.0 as *mut c_void)
    }
}

pub fn run() -> i32 {
    match start() {
        Ok(code) => code,
        Err(e) => {
            message(None, &format!("Freefall could not start: {e}"), MB_ICONERROR);
            1
        }
    }
}

fn start() -> Result<i32, String> {
    // SAFETY: plain Win32 calls on this thread, which owns every window
    // created here and runs their message loop.
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        let instance: HINSTANCE = GetModuleHandleW(None).map_err(|e| e.to_string())?.into();
        let class = w!("FreefallTaskWindow");
        let icon = LoadIconW(None, IDI_APPLICATION).unwrap_or_default();
        let wc = WNDCLASSW {
            lpfnWndProc: Some(wndproc),
            hInstance: instance,
            lpszClassName: class,
            hIcon: icon,
            hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
            hbrBackground: HBRUSH((COLOR_WINDOW.0 + 1) as usize as *mut c_void),
            ..Default::default()
        };
        if RegisterClassW(&wc) == 0 {
            return Err("cannot register the window class".into());
        }
        let window = CreateWindowExW(
            WS_EX_TOPMOST | WS_EX_TOOLWINDOW,
            class,
            w!("Freefall"),
            WS_OVERLAPPED | WS_CAPTION | WS_SYSMENU,
            CW_USEDEFAULT,
            CW_USEDEFAULT,
            WIDTH,
            HEIGHT,
            None,
            None,
            Some(instance),
            None,
        )
        .map_err(|e| e.to_string())?;

        let font = GetStockObject(DEFAULT_GUI_FONT);
        let child = |class: PCWSTR, text: &str, style: u32, x, y, w, h, id: usize| -> HWND {
            let text = wide(text);
            let hwnd = CreateWindowExW(
                WINDOW_EX_STYLE(0),
                class,
                PCWSTR(text.as_ptr()),
                WS_CHILD | WS_VISIBLE | WINDOW_STYLE(style),
                x,
                y,
                w,
                h,
                Some(window),
                Some(HMENU(id as *mut c_void)),
                Some(instance),
                None,
            )
            .unwrap_or_default();
            SendMessageW(hwnd, WM_SETFONT, Some(WPARAM(font.0 as usize)), Some(LPARAM(1)));
            hwnd
        };
        let edit_box = (WS_BORDER.0 | WS_TABSTOP.0) | ES_AUTOHSCROLL as u32;
        child(w!("STATIC"), "What should Freefall do?", 0, 12, 12, 420, 18, 0);
        let text = child(w!("EDIT"), "", edit_box, 12, 32, 420, 24, ID_TEXT);
        child(w!("STATIC"), "Mode", 0, 12, 66, 60, 18, 0);
        let mode = child(
            w!("COMBOBOX"),
            "",
            WS_TABSTOP.0 | WS_VSCROLL.0 | CBS_DROPDOWNLIST as u32,
            72,
            62,
            360,
            200,
            ID_MODE,
        );
        child(w!("STATIC"), "App (optional, e.g. notepad)", 0, 12, 98, 200, 18, 0);
        let app_box = child(w!("EDIT"), "", edit_box, 212, 94, 220, 24, ID_APP);
        child(w!("STATIC"), "Model key", 0, 12, 132, 70, 18, 0);
        let provider = child(
            w!("COMBOBOX"),
            "",
            WS_TABSTOP.0 | WS_VSCROLL.0 | CBS_DROPDOWNLIST as u32,
            82,
            128,
            120,
            200,
            ID_PROVIDER,
        );
        let key = child(w!("EDIT"), "", edit_box | ES_PASSWORD as u32, 208, 128, 150, 24, ID_KEY);
        child(w!("BUTTON"), "Save key", WS_TABSTOP.0, 362, 127, 70, 26, ID_SAVE_KEY);
        let run = child(
            w!("BUTTON"),
            "Run",
            WS_TABSTOP.0 | BS_DEFPUSHBUTTON as u32,
            12,
            164,
            100,
            28,
            ID_RUN,
        );
        let stop_button = child(
            w!("BUTTON"),
            "Stop",
            WS_TABSTOP.0 | BS_PUSHBUTTON as u32,
            120,
            164,
            100,
            28,
            ID_STOP,
        );
        let status = child(
            w!("STATIC"),
            "Ready. Esc twice stops everything.",
            0,
            230,
            170,
            210,
            18,
            ID_STATUS,
        );
        let log = child(
            w!("EDIT"),
            "",
            WS_BORDER.0 | WS_VSCROLL.0 | (ES_MULTILINE | ES_READONLY | ES_AUTOVSCROLL) as u32,
            12,
            202,
            420,
            200,
            ID_LOG,
        );
        let _ = EnableWindow(stop_button, false);

        let settings_path = settings::default_path();
        let settings = settings::load(settings_path.as_deref());
        for (_, label) in MODES {
            let label = wide(label);
            SendMessageW(
                mode,
                CB_ADDSTRING,
                Some(WPARAM(0)),
                Some(LPARAM(label.as_ptr() as isize)),
            );
        }
        SendMessageW(mode, CB_SETCURSEL, Some(WPARAM(settings.mode_index())), Some(LPARAM(0)));
        for (label, _, _) in keys::PROVIDERS {
            let label = wide(label);
            SendMessageW(
                provider,
                CB_ADDSTRING,
                Some(WPARAM(0)),
                Some(LPARAM(label.as_ptr() as isize)),
            );
        }
        SendMessageW(provider, CB_SETCURSEL, Some(WPARAM(0)), Some(LPARAM(0)));
        // Saved keys go into this process's environment before any brain
        // starts, so the brain reads them as it reads the shell's.
        let loaded = creds::load_into_env();
        // The planner that goes with the last key saved; with none chosen
        // yet, the one of the first saved key (a key saved before the app
        // remembered planners).
        let mut settings = settings;
        if settings.planner.is_empty()
            && let Some(first) = loaded.first()
            && let Some((_, _, planner)) = keys::PROVIDERS.iter().find(|(_, v, _)| v == first)
        {
            settings.planner = planner.to_string();
        }
        if !settings.planner.is_empty() {
            creds::set_env(keys::PLANNER_ENV, &settings.planner);
        }
        let planner_line = (!settings.planner.is_empty()).then(|| format!("Model: {}", settings.planner));
        let app_text = wide(&settings.private_app);
        let _ = SetWindowTextW(app_box, PCWSTR(app_text.as_ptr()));

        // The notification-area icon: left click opens the task window,
        // right click offers Open and Quit.
        let mut tray = NOTIFYICONDATAW {
            cbSize: std::mem::size_of::<NOTIFYICONDATAW>() as u32,
            hWnd: window,
            uID: 1,
            uFlags: NIF_ICON | NIF_MESSAGE | NIF_TIP,
            uCallbackMessage: WM_TRAY,
            hIcon: icon,
            ..Default::default()
        };
        let tip = wide("Freefall");
        tray.szTip[..tip.len()].copy_from_slice(&tip);
        if !Shell_NotifyIconW(NIM_ADD, &tray).as_bool() {
            return Err("cannot add the notification-area icon".into());
        }

        let (tx, rx) = channel();
        let shortcut = settings.hotkey.clone();
        APP.with(|a| {
            *a.borrow_mut() = Some(App {
                window,
                text,
                mode,
                app_box,
                provider,
                key,
                run,
                stop_button,
                log,
                status,
                settings,
                settings_path,
                tx,
                rx,
                stop: Arc::new(AtomicBool::new(false)),
                running: false,
                brain: Arc::new(Mutex::new(Brain::default())),
                tray,
            })
        });

        match hotkey::parse(&shortcut) {
            Ok(k) => {
                if RegisterHotKey(Some(window), HOTKEY_ID, HOT_KEY_MODIFIERS(k.register_flags()), k.vk).is_err() {
                    append_log(&format!(
                        "The shortcut {shortcut} is taken by another app; open Freefall from its icon instead."
                    ));
                }
            }
            Err(e) => append_log(&format!("Shortcut not set: {e}")),
        }
        if !loaded.is_empty() {
            append_log(&format!("Model keys from Credential Manager: {}", loaded.join(", ")));
        }
        if let Some(line) = planner_line {
            append_log(&line);
        }
        append_log(&format!(
            "Freefall is in the notification area. {shortcut} opens this window. Nothing is captured until you run a task and accept."
        ));
        show();

        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).as_bool() {
            // Tab between fields and Enter for Run, as in a dialog.
            if IsDialogMessageW(window, &msg).as_bool() {
                continue;
            }
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
        Ok(msg.wParam.0 as i32)
    }
}

fn with_app<R>(f: impl FnOnce(&mut App) -> R) -> Option<R> {
    APP.with(|a| a.borrow_mut().as_mut().map(f))
}

fn message(owner: Option<HWND>, text: &str, style: MESSAGEBOX_STYLE) -> MESSAGEBOX_RESULT {
    let text = wide(text);
    // SAFETY: a modal message box; the strings outlive the call.
    unsafe {
        MessageBoxW(
            owner,
            PCWSTR(text.as_ptr()),
            w!("Freefall"),
            style | MB_TOPMOST | MB_SETFOREGROUND,
        )
    }
}

/// A Yes/No question from the worker thread that never blocks the task for
/// good: after `limit`, or as soon as Stop is pressed, it answers No itself.
/// (A dialog hidden behind other windows left the task "Stopping..." for
/// minutes on a real desktop.)
fn ask_until(text: &str, style: MESSAGEBOX_STYLE, limit: std::time::Duration, stop: &Arc<AtomicBool>) -> bool {
    use windows::Win32::System::Threading::GetCurrentThreadId;

    extern "system" fn answer_no(hwnd: HWND, _: LPARAM) -> windows::core::BOOL {
        // SAFETY: posting to a dialog of this process.
        unsafe {
            let _ = PostMessageW(Some(hwnd), WM_COMMAND, WPARAM(IDNO.0 as usize), LPARAM(0));
        }
        true.into()
    }

    // SAFETY: plain thread id query.
    let thread = unsafe { GetCurrentThreadId() };
    let done = Arc::new(AtomicBool::new(false));
    let (finished, stopped) = (done.clone(), stop.clone());
    let watcher = std::thread::spawn(move || {
        let start = std::time::Instant::now();
        while !finished.load(Ordering::SeqCst) {
            if stopped.load(Ordering::SeqCst) || start.elapsed() >= limit {
                // SAFETY: enumerates the asking thread's windows (its dialog).
                unsafe {
                    let _ = EnumThreadWindows(thread, Some(answer_no), LPARAM(0));
                }
            }
            std::thread::sleep(std::time::Duration::from_millis(100));
        }
    });
    let yes = message(None, text, style) == IDYES;
    done.store(true, Ordering::SeqCst);
    let _ = watcher.join();
    yes && !stop.load(Ordering::SeqCst)
}

fn window_text(hwnd: HWND) -> String {
    // SAFETY: the buffer is as long as the length asked for, plus the nul.
    unsafe {
        let len = GetWindowTextLengthW(hwnd).max(0) as usize;
        let mut buf = vec![0u16; len + 1];
        let n = GetWindowTextW(hwnd, &mut buf).max(0) as usize;
        String::from_utf16_lossy(&buf[..n])
    }
}

fn set_text(hwnd: HWND, text: &str) {
    let text = wide(text);
    // SAFETY: the string outlives the call.
    unsafe {
        let _ = SetWindowTextW(hwnd, PCWSTR(text.as_ptr()));
    }
}

fn append_log(line: &str) {
    with_app(|app| {
        let text = wide(&format!("{line}\r\n"));
        // SAFETY: messages to our own edit control; the string outlives them.
        unsafe {
            SendMessageW(app.log, EM_SETSEL, Some(WPARAM(usize::MAX)), Some(LPARAM(-1)));
            SendMessageW(
                app.log,
                EM_REPLACESEL,
                Some(WPARAM(0)),
                Some(LPARAM(text.as_ptr() as isize)),
            );
        }
    });
}

fn show() {
    with_app(|app| {
        // SAFETY: our own windows, on their thread.
        unsafe {
            let _ = ShowWindow(app.window, SW_SHOW);
            let _ = SetForegroundWindow(app.window);
            let _ = SetFocus(Some(app.text));
        }
    });
}

fn set_running(app: &mut App, running: bool) {
    app.running = running;
    // SAFETY: our own controls, on their thread.
    unsafe {
        let _ = EnableWindow(app.run, !running);
        let _ = EnableWindow(app.stop_button, running);
    }
}

/// Run: check the request, remember the settings, and start the worker.
fn run_task() {
    let started = with_app(|app| -> Result<(), String> {
        if app.running {
            return Ok(());
        }
        // SAFETY: a message to our own combo box.
        let index = unsafe { SendMessageW(app.mode, CB_GETCURSEL, None, None).0 };
        app.settings.set_mode_index(index.max(0) as usize);
        app.settings.private_app = window_text(app.app_box).trim().to_string();
        let request = window_text(app.text);
        let brain_url = app
            .brain
            .lock()
            .ok()
            .and_then(|b| b.url.clone())
            .unwrap_or_else(|| DEFAULT_BRAIN_URL.to_string());
        let a = task::args(&app.settings, &request, &brain_url)?;
        let drive = a.mode == freefall_client_core::protocol::Mode::Drive;
        if drive && message(Some(app.window), &task::drive_question(&a), MB_YESNO | MB_ICONWARNING) != IDYES {
            return Err("Not started: drive mode needs your yes.".into());
        }
        if let Err(e) = settings::save(app.settings_path.as_deref(), &app.settings) {
            let _ = app.tx.send(Msg::Line(e));
        }
        app.stop.store(false, Ordering::SeqCst);
        set_running(app, true);
        set_text(app.status, "Starting...");
        let _ = app.tx.send(Msg::Line(format!("> {}", request.trim())));
        let tx = app.tx.clone();
        let stop = app.stop.clone();
        let brain = app.brain.clone();
        let handle = Handle(app.window.0 as isize);
        std::thread::Builder::new()
            .name("freefall-task".into())
            .spawn(move || worker(a, drive, tx, stop, brain, handle))
            .map_err(|e| format!("cannot start the task: {e}"))?;
        Ok(())
    });
    if let Some(Err(e)) = started {
        with_app(|app| set_text(app.status, &e));
        append_log(&e);
    }
}

/// The worker thread: make sure a brain listens, then run one session.
fn worker(
    a: freefall_client_core::runner::Args,
    drive_consent: bool,
    tx: Sender<Msg>,
    stop: Arc<AtomicBool>,
    brain: Arc<Mutex<Brain>>,
    window: Handle,
) {
    let send = move |tx: &Sender<Msg>, m: Msg| {
        let _ = tx.send(m);
        // SAFETY: posting to a window of this process; harmless if it closed.
        unsafe {
            let _ = PostMessageW(Some(window.hwnd()), WM_WAKE, WPARAM(0), LPARAM(0));
        }
    };
    let result = (|| -> Result<(), String> {
        let exe = std::env::current_exe().unwrap_or_default();
        let (url, token) = {
            let mut b = brain.lock().map_err(|_| "brain state poisoned")?;
            send(&tx, Msg::Status("Starting Freefall's brain...".into()));
            let ensured = brain::ensure_with(&a.brain, &exe, brain::START_WAIT, b.token.clone())?;
            if let Some(started) = ensured.started {
                for note in started.notes() {
                    send(&tx, Msg::Line(format!("brain: {note}")));
                }
                b.started = Some(started);
            }
            if ensured.owner_token.is_some() {
                b.token = ensured.owner_token.clone();
            }
            b.url = Some(ensured.url.clone());
            (ensured.url, ensured.owner_token)
        };
        let a = freefall_client_core::runner::Args { brain: url, ..a };
        send(&tx, Msg::Status("Running. Esc twice or Stop ends it.".into()));
        let ask_tx = tx.clone();
        let consent_stop = stop.clone();
        let confirm_stop = stop.clone();
        let confirm_tx = tx.clone();
        let gate = Gate::new(
            consent::default_path(),
            false,
            Box::new(move |question| {
                send(&ask_tx, Msg::Status("Waiting for your OK...".into()));
                let yes = ask_until(
                    &task::consent_question(question),
                    MB_YESNO | MB_ICONQUESTION,
                    std::time::Duration::from_secs(120),
                    &consent_stop,
                );
                task::consent_answer(yes)
            }),
        )
        .sharing(task::disclosure(&a));
        let stop_events = stop.clone();
        let line_tx = tx.clone();
        freefall_windows::run_session(
            &a,
            token,
            gate,
            freefall_client_core::runner::AppUi {
                drive_consent,
                // Sends, deletes, purchases and keys on an unknown element:
                // the user answers each one, No by default.
                confirm: Some(Box::new(move |summary: &str, countdown: f64| {
                    // Answer a little before the brain gives up waiting.
                    let limit = std::time::Duration::from_secs_f64((countdown - 2.0).clamp(5.0, 120.0));
                    send(
                        &confirm_tx,
                        Msg::Status("Freefall asks before a step: answer in its dialog.".into()),
                    );
                    send(&confirm_tx, Msg::Line(format!("confirm? {summary}")));
                    ask_until(
                        &task::confirm_question(summary),
                        MB_YESNO | MB_ICONWARNING | MB_DEFBUTTON2,
                        limit,
                        &confirm_stop,
                    )
                })),
            },
            move || {
                if stop_events.swap(false, Ordering::SeqCst) {
                    freefall_windows::win::monitor::stop_events().to_vec()
                } else {
                    Vec::new()
                }
            },
            move |line| send(&line_tx, Msg::Line(line)),
        )
    })();
    send(&tx, Msg::Finished(task::outcome(&result)));
}

/// Lines from the worker, shown on the UI thread.
fn drain() {
    let msgs: Vec<Msg> = with_app(|app| app.rx.try_iter().collect()).unwrap_or_default();
    for m in msgs {
        match m {
            Msg::Status(s) => {
                with_app(|app| set_text(app.status, &s));
            }
            Msg::Line(line) => match task::classify(&line) {
                task::Line::Reply(reply) => append_log(&format!("Freefall: {reply}")),
                task::Line::Detail(detail) => append_log(&format!("  {detail}")),
            },
            Msg::Finished(status) => {
                append_log(&status);
                with_app(|app| {
                    set_text(app.status, &status);
                    set_running(app, false);
                });
            }
        }
    }
}

/// Save key: into Credential Manager and this process's environment. A brain
/// the app started earlier did not see it: it is stopped, and the next task
/// starts one that does.
fn save_key() {
    let saved = with_app(|app| -> Result<String, String> {
        // SAFETY: a message to our own combo box.
        let index = unsafe { SendMessageW(app.provider, CB_GETCURSEL, None, None).0 };
        let (label, variable, planner) = keys::PROVIDERS[index.clamp(0, keys::PROVIDERS.len() as isize - 1) as usize];
        let key = keys::clean(&window_text(app.key))?;
        creds::write(variable, &key)?;
        creds::set_env(variable, &key);
        // The key just saved picks the model too.
        creds::set_env(keys::PLANNER_ENV, planner);
        app.settings.planner = planner.to_string();
        settings::save(app.settings_path.as_deref(), &app.settings)?;
        set_text(app.key, "");
        let restart = if app.running {
            "It applies from the next task."
        } else {
            if let Ok(mut b) = app.brain.lock() {
                *b = Brain::default();
            }
            "The brain restarts with it on the next task."
        };
        Ok(format!(
            "{label} key {} in Credential Manager. Model: {planner}. {restart}",
            keys::masked(&key)
        ))
    });
    if let Some(Ok(line) | Err(line)) = saved {
        append_log(&line);
    }
}

fn tray_menu(window: HWND) {
    // SAFETY: a popup menu owned and destroyed here, on the UI thread.
    unsafe {
        let Ok(menu) = CreatePopupMenu() else { return };
        let _ = AppendMenuW(menu, MF_STRING, MENU_OPEN, w!("Open Freefall"));
        let _ = AppendMenuW(menu, MF_STRING, MENU_QUIT, w!("Quit"));
        let mut pt = POINT::default();
        let _ = GetCursorPos(&mut pt);
        // The menu closes when clicked away only if our window is in front.
        let _ = SetForegroundWindow(window);
        let _ = TrackPopupMenu(menu, TPM_RIGHTBUTTON, pt.x, pt.y, None, window, None);
        let _ = DestroyMenu(menu);
    }
}

fn quit(window: HWND) {
    let running = with_app(|app| app.running).unwrap_or(false);
    if running
        && message(
            Some(window),
            "A task is still running. Stop it and quit?",
            MB_YESNO | MB_ICONQUESTION,
        ) != IDYES
    {
        return;
    }
    with_app(|app| app.stop.store(true, Ordering::SeqCst));
    // SAFETY: our own window, on its thread.
    unsafe {
        let _ = DestroyWindow(window);
    }
}

extern "system" fn wndproc(window: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    // SAFETY: the window procedure of our own window class.
    unsafe {
        match msg {
            WM_COMMAND => {
                let id = wparam.0 & 0xFFFF;
                match id {
                    ID_RUN => run_task(),
                    ID_SAVE_KEY => save_key(),
                    ID_STOP => {
                        with_app(|app| {
                            app.stop.store(true, Ordering::SeqCst);
                            set_text(app.status, "Stopping...");
                        });
                    }
                    MENU_OPEN => show(),
                    MENU_QUIT => quit(window),
                    // IsDialogMessage sends Esc as IDCANCEL: hide, as a popover does.
                    id if id == IDCANCEL.0 as usize => {
                        let _ = ShowWindow(window, SW_HIDE);
                    }
                    _ => {}
                }
                LRESULT(0)
            }
            WM_TRAY => {
                match lparam.0 as u32 {
                    WM_LBUTTONUP => show(),
                    WM_RBUTTONUP | WM_CONTEXTMENU => tray_menu(window),
                    _ => {}
                }
                LRESULT(0)
            }
            WM_HOTKEY => {
                if wparam.0 as i32 == HOTKEY_ID {
                    show();
                }
                LRESULT(0)
            }
            WM_WAKE => {
                drain();
                LRESULT(0)
            }
            WM_CLOSE => {
                // Closing the window keeps Freefall in the notification area.
                let _ = ShowWindow(window, SW_HIDE);
                LRESULT(0)
            }
            WM_DESTROY => {
                let _ = UnregisterHotKey(Some(window), HOTKEY_ID);
                with_app(|app| {
                    let _ = Shell_NotifyIconW(NIM_DELETE, &app.tray);
                    // Stops a brain this app started.
                    if let Ok(mut b) = app.brain.lock() {
                        b.started = None;
                    }
                });
                PostQuitMessage(0);
                LRESULT(0)
            }
            _ => DefWindowProcW(window, msg, wparam, lparam),
        }
    }
}
