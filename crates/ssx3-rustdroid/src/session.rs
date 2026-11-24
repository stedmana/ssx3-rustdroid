//! The session pump: one Activity's events → the engine thread.
//!
//! android-activity runs `android_main` on a thread of its own for each
//! Activity instance. That thread only polls the Activity's events and
//! forwards them ([`Msg`]); the game runs on the engine thread
//! ([`crate::engine_thread`]) whatever happens to the Activity.
//!
//! - `InitWindow` / `TerminateWindow`: offer / revoke the window
//!   ([`crate::window`]). Revoking blocks this callback (and so the
//!   Activity's `onNativeWindowDestroyed`) until the engine thread has
//!   dropped its surface.
//! - `Resume` / `Pause`: the engine runs only while resumed with a window.
//! - Input: gamepad and keyboard events → [`Controls`] → the physical pad;
//!   touchscreen events → the pointers down → the engine thread's on-screen
//!   pad ([`crate::onscreen`]), which merges both into pad 1.
//! - `Destroy`: if the Activity is finishing, the game ends with it: the
//!   engine shuts down and the `:game` process exits (a new start is a cold
//!   boot, from the saves). Otherwise (the system recreating the Activity),
//!   this `android_main` returns and the next one picks the same game up.

use std::sync::mpsc;
use std::time::Duration;

use android_activity::input::{InputEvent, KeyAction, MotionAction, Source};
use android_activity::{AndroidApp, InputStatus, MainEvent, PollEvent};
use jni::objects::JObject;
use jni::{jni_sig, jni_str, Env, JavaVM};

use crate::engine_thread::{Game, Msg};
use crate::input::touch::Touch;
use crate::input::{Controls, PadState, Used};

/// How long `TerminateWindow` waits for the engine thread to drop its surface
/// (a long game frame); past it, Android is let go on (and the window may
/// fail under the engine, which recreates its surface).
const REVOKE_TIMEOUT: Duration = Duration::from_secs(3);

/// Pump this Activity's events until it is destroyed.
pub fn run(app: AndroidApp, game: &'static Game) {
    log::info!("session start");
    let mut controls = Controls::default();
    let mut sent = PadState::default();
    let mut destroyed = false;
    while !destroyed {
        // One `PollEvent` arm today; the match leaves room for the others.
        #[allow(clippy::single_match)]
        app.poll_events(None, |event| match event {
            PollEvent::Main(e) => match e {
                MainEvent::InitWindow { .. } => {
                    if let Some(w) = app.native_window() {
                        log::info!("window {}x{}", w.width(), w.height());
                        game.slot.offer(w);
                        game.send(Msg::Window);
                        if let Some(hz) = refresh_rate(&app) {
                            game.send(Msg::DisplayHz(hz));
                        }
                    }
                }
                MainEvent::TerminateWindow { .. } => {
                    game.send(Msg::Window);
                    if game.slot.revoke(REVOKE_TIMEOUT) {
                        log::info!("window released");
                    } else {
                        log::warn!("the engine thread kept the window past {REVOKE_TIMEOUT:?}");
                    }
                }
                MainEvent::WindowResized { .. }
                | MainEvent::ContentRectChanged { .. }
                | MainEvent::ConfigChanged { .. } => game.send(Msg::Resized),
                MainEvent::Resume { .. } => game.send(Msg::Resumed(true)),
                MainEvent::Pause => game.send(Msg::Resumed(false)),
                MainEvent::LostFocus => {
                    // Nothing stays held while another window has the input.
                    controls.clear();
                    send_pad(game, &controls, &mut sent);
                    game.send(Msg::Touch(Vec::new()));
                }
                MainEvent::LowMemory => log::warn!("low memory"),
                MainEvent::Destroy => destroyed = true,
                MainEvent::InputAvailable => {
                    pump_input(&app, game, &mut controls);
                    if send_pad(game, &controls, &mut sent) {
                        game.send(Msg::PhysicalInput);
                    }
                }
                _ => {}
            },
            _ => {}
        });
    }
    log::info!("session end (Activity destroyed)");
    if is_finishing(&app) {
        let (ack, done) = mpsc::sync_channel(1);
        game.send(Msg::Quit(ack));
        if done.recv_timeout(Duration::from_secs(3)).is_err() {
            log::warn!("the engine did not shut down in time");
        }
        log::info!("finishing: exiting the game process");
        std::process::exit(0);
    }
}

/// Send the physical pad when it changed (and say so).
fn send_pad(game: &Game, controls: &Controls, sent: &mut PadState) -> bool {
    let pad = controls.pad();
    if pad != *sent {
        *sent = pad;
        game.send(Msg::Pad(pad));
        return true;
    }
    false
}

/// Read the queued input events: keys and joysticks into `controls`,
/// touches to the engine thread.
fn pump_input(app: &AndroidApp, game: &Game, controls: &mut Controls) {
    // (Also re-arms the input queue on the looper.)
    let mut events = match app.input_events_iter() {
        Ok(it) => it,
        Err(e) => {
            log::warn!("input events: {e}");
            return;
        }
    };
    while events.next(|event| match event {
        InputEvent::KeyEvent(k) => {
            let down = match k.action() {
                KeyAction::Down => true,
                KeyAction::Up => false,
                _ => return InputStatus::Unhandled,
            };
            match controls.key(k.key_code().into(), down) {
                Used::Yes => InputStatus::Handled,
                Used::No => InputStatus::Unhandled,
            }
        }
        InputEvent::MotionEvent(m) if m.source().is_joystick_class() => {
            if m.action() != MotionAction::Move {
                return InputStatus::Unhandled;
            }
            let p = m.pointer_at_index(0);
            controls.joystick(m.device_id(), |axis| p.axis_value(axis.into()));
            InputStatus::Handled
        }
        InputEvent::MotionEvent(m) if m.source() == Source::Touchscreen => {
            // The pointers still down after this event.
            let lifted = match m.action() {
                MotionAction::Up | MotionAction::Cancel => {
                    game.send(Msg::Touch(Vec::new()));
                    return InputStatus::Handled;
                }
                MotionAction::PointerUp => Some(m.pointer_index()),
                MotionAction::Down | MotionAction::PointerDown | MotionAction::Move => None,
                _ => return InputStatus::Unhandled,
            };
            let touches = m
                .pointers()
                .filter(|p| Some(p.pointer_index()) != lifted)
                .map(|p| Touch {
                    id: p.pointer_id(),
                    x: p.x(),
                    y: p.y(),
                })
                .collect();
            game.send(Msg::Touch(touches));
            InputStatus::Handled
        }
        _ => InputStatus::Unhandled,
    }) {}
}

/// Run `f` with the Activity object on this (attached) thread.
fn with_activity<T>(
    app: &AndroidApp,
    f: impl FnOnce(&mut Env, &JObject) -> jni::errors::Result<T>,
) -> jni::errors::Result<T> {
    // SAFETY: the pointers are the process's JavaVM and the Activity's global
    // reference, valid while the Activity exists (this session).
    let vm = unsafe { JavaVM::from_raw(app.vm_as_ptr().cast()) };
    let activity = app.activity_as_ptr() as jni::sys::jobject;
    vm.attach_current_thread(|env| {
        let activity = unsafe { env.as_cast_raw::<JObject>(&activity) }?;
        f(env, &activity)
    })
}

/// `Activity.isFinishing()` (true when it cannot be asked: end the game).
fn is_finishing(app: &AndroidApp) -> bool {
    with_activity(app, |env, a| {
        env.call_method(a, jni_str!("isFinishing"), jni_sig!("()Z"), &[])?
            .z()
    })
    .unwrap_or_else(|e| {
        log::warn!("isFinishing: {e}");
        true
    })
}

/// The window's display refresh rate (`Activity.getDisplay().getRefreshRate()`,
/// API 30+; `WindowManager.getDefaultDisplay()` before).
fn refresh_rate(app: &AndroidApp) -> Option<f32> {
    with_activity(app, |env, a| {
        let wm = env
            .call_method(
                a,
                jni_str!("getWindowManager"),
                jni_sig!("()Landroid/view/WindowManager;"),
                &[],
            )?
            .l()?;
        let display = env
            .call_method(
                &wm,
                jni_str!("getDefaultDisplay"),
                jni_sig!("()Landroid/view/Display;"),
                &[],
            )?
            .l()?;
        env.call_method(&display, jni_str!("getRefreshRate"), jni_sig!("()F"), &[])?
            .f()
    })
    .map_err(|e| log::warn!("refresh rate: {e}"))
    .ok()
    .filter(|hz| (20.0..=500.0).contains(hz))
}
