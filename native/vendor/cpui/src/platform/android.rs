//! Android features through JNI: insets, system bar icons, dark mode, clipboard and input method
//! support through the input view of `CpuiActivity`.

#![allow(unsafe_code)] // VM and activity from raw pointers

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, OnceLock};

use jni::objects::{JClass, JObject, JString};
use jni::refs::Reference;
use jni::sys::jint;
use jni::{Env, JValue, JavaVM, NativeMethod, jni_sig, jni_str, native_method};

use super::TextEvent;
use winit::platform::android::activity::AndroidApp;

/// Light status and navigation bar flags of `WindowInsetsController` (dark icons).
const LIGHT_BARS: i32 = 0x8 | 0x10;

static APP: OnceLock<AndroidApp> = OnceLock::new();

/// The activity is `CpuiActivity`, whose input view hosts the input method.
static TEXT_INPUT: AtomicBool = AtomicBool::new(false);

static TEXT_ACTIVE: AtomicBool = AtomicBool::new(false);

/// Text input not yet delivered.
static TEXT_EVENTS: Mutex<Vec<TextEvent>> = Mutex::new(Vec::new());

/// Implements `CpuiInputConnection.textEvent(int, String)`.
#[allow(deprecated)] // the macro calls the deprecated `fetch_update`
const TEXT_EVENT: NativeMethod = native_method! {
    static fn text_event(kind: jint, text: JString) -> (),
};

/// Stores the activity and registers the native method for `CpuiActivity`.
pub(crate) fn set_app(app: &AndroidApp) {
    let _ = APP.set(app.clone());
    TEXT_INPUT.store(register_text_input().is_some(), Ordering::Relaxed);
}

/// Finds `dev.cpui.CpuiInputConnection` through the activity's class loader.
fn register_text_input() -> Option<()> {
    with_activity(|env, activity| {
        let loader = env.call_method(
            activity,
            jni_str!("getClassLoader"),
            jni_sig!("()Ljava/lang/ClassLoader;"),
            &[],
        )?;
        let name = JObject::from(env.new_string("dev.cpui.CpuiInputConnection")?);
        let class = env.call_method(
            &loader.l()?,
            jni_str!("loadClass"),
            jni_sig!("(Ljava/lang/String;)Ljava/lang/Class;"),
            &[JValue::Object(&name)],
        )?;
        let class = env.cast_local::<JClass>(class.l()?)?;
        // SAFETY: `native_method!` matches the signature; Java declares it static.
        unsafe { env.register_native_methods(&class, &[TEXT_EVENT]) }
    })
}

/// Queues an event and wakes the event loop.
fn text_event<'local>(
    env: &mut Env<'local>,
    _class: JClass<'local>,
    kind: jint,
    text: JString<'local>,
) -> jni::errors::Result<()> {
    let text = if text.is_null() {
        String::new()
    } else {
        text.try_to_string(env)?
    };
    let event = match kind {
        0 => TextEvent::Commit(text),
        1 => TextEvent::Preedit(text),
        2 => TextEvent::Backspace,
        3 => TextEvent::Enter,
        _ => return Ok(()),
    };
    if TEXT_ACTIVE.load(Ordering::Relaxed) {
        TEXT_EVENTS.lock().unwrap_or_else(|e| e.into_inner()).push(event);
        if let Some(app) = APP.get() {
            app.create_waker().wake();
        }
    }
    Ok(())
}

pub(crate) fn text_pending() -> bool {
    !TEXT_EVENTS.lock().unwrap_or_else(|e| e.into_inner()).is_empty()
}

pub(crate) fn take_text_events() -> Vec<TextEvent> {
    std::mem::take(&mut *TEXT_EVENTS.lock().unwrap_or_else(|e| e.into_inner()))
}

/// With `CpuiActivity`, starts or ends text input by focus (restarting if `switched`) and returns
/// true.
pub(crate) fn sync_text_input(focused: bool, switched: bool) -> bool {
    if !TEXT_INPUT.load(Ordering::Relaxed) {
        return false;
    }
    if TEXT_ACTIVE.swap(focused, Ordering::Relaxed) != focused {
        if !focused {
            take_text_events();
        }
        set_text_input(focused);
    } else if switched {
        take_text_events();
        with_activity(|env, activity| {
            env.call_method(activity, jni_str!("restartTextInput"), jni_sig!("()V"), &[])?;
            Ok(())
        });
    }
    true
}

/// Starts input and shows the keyboard, or ends and hides it.
fn set_text_input(on: bool) {
    with_activity(|env, activity| {
        env.call_method(
            activity,
            jni_str!("setTextInput"),
            jni_sig!("(Z)V"),
            &[JValue::Bool(on)],
        )?;
        Ok(())
    });
}

/// Night mode bits of `Configuration.uiMode`.
const UI_MODE_NIGHT_MASK: i32 = 0x30;

const UI_MODE_NIGHT_YES: i32 = 0x20;

pub(crate) fn night_mode() -> bool {
    with_activity(|env, activity| {
        let resources = env.call_method(
            activity,
            jni_str!("getResources"),
            jni_sig!("()Landroid/content/res/Resources;"),
            &[],
        )?;
        let config = env.call_method(
            &resources.l()?,
            jni_str!("getConfiguration"),
            jni_sig!("()Landroid/content/res/Configuration;"),
            &[],
        )?;
        let mode = env.get_field(&config.l()?, jni_str!("uiMode"), jni_sig!(jint))?.i()?;
        Ok(mode & UI_MODE_NIGHT_MASK == UI_MODE_NIGHT_YES)
    })
    .unwrap_or(false)
}

pub(crate) fn show_keyboard() {
    if TEXT_INPUT.load(Ordering::Relaxed) {
        set_text_input(true);
    } else if let Some(app) = APP.get() {
        app.show_soft_input(false);
    }
}

pub(crate) fn clipboard_text() -> Option<String> {
    with_activity(|env, activity| {
        let Some(manager) = clipboard(env, activity)? else {
            return Ok(None);
        };
        let clip = env
            .call_method(
                &manager,
                jni_str!("getPrimaryClip"),
                jni_sig!("()Landroid/content/ClipData;"),
                &[],
            )?
            .l()?;
        if clip.is_null()
            || env.call_method(&clip, jni_str!("getItemCount"), jni_sig!("()I"), &[])?.i()? == 0
        {
            return Ok(None);
        }
        let item = env.call_method(
            &clip,
            jni_str!("getItemAt"),
            jni_sig!("(I)Landroid/content/ClipData$Item;"),
            &[JValue::Int(0)],
        )?;
        let text = env
            .call_method(
                &item.l()?,
                jni_str!("coerceToText"),
                jni_sig!("(Landroid/content/Context;)Ljava/lang/CharSequence;"),
                &[JValue::Object(activity)],
            )?
            .l()?;
        if text.is_null() {
            return Ok(None);
        }
        let text = env.call_method(
            &text,
            jni_str!("toString"),
            jni_sig!("()Ljava/lang/String;"),
            &[],
        )?;
        let text = env.cast_local::<JString>(text.l()?)?;
        Ok(Some(text.try_to_string(env)?))
    })
    .flatten()
}

pub(crate) fn set_clipboard_text(text: &str) {
    with_activity(|env, activity| {
        let Some(manager) = clipboard(env, activity)? else {
            return Ok(());
        };
        let label = JObject::from(env.new_string("")?);
        let text = JObject::from(env.new_string(text)?);
        let clip = env.call_static_method(
            jni_str!("android/content/ClipData"),
            jni_str!("newPlainText"),
            jni_sig!(
                "(Ljava/lang/CharSequence;Ljava/lang/CharSequence;)Landroid/content/ClipData;"
            ),
            &[JValue::Object(&label), JValue::Object(&text)],
        )?;
        env.call_method(
            &manager,
            jni_str!("setPrimaryClip"),
            jni_sig!("(Landroid/content/ClipData;)V"),
            &[JValue::Object(&clip.l()?)],
        )?;
        Ok(())
    });
}

fn clipboard<'local>(
    env: &mut Env<'local>,
    activity: &JObject<'_>,
) -> jni::errors::Result<Option<JObject<'local>>> {
    let name = JObject::from(env.new_string("clipboard")?);
    let manager = env
        .call_method(
            activity,
            jni_str!("getSystemService"),
            jni_sig!("(Ljava/lang/String;)Ljava/lang/Object;"),
            &[JValue::Object(&name)],
        )?
        .l()?;
    Ok((!manager.is_null()).then_some(manager))
}

/// Calls `f` with the activity; `jni` clears Java exceptions and `None` is returned.
fn with_activity<T>(
    f: impl FnOnce(&mut Env<'_>, &JObject<'_>) -> jni::errors::Result<T>,
) -> Option<T> {
    let app = APP.get()?;
    // SAFETY: the VM pointer is valid for the life of the process.
    let vm = unsafe { JavaVM::from_raw(app.vm_as_ptr().cast()) };
    let result = vm.attach_current_thread(|env| {
        env.with_local_frame(8, |env| {
            // SAFETY: a global reference held by android-activity; `JObject` keeps it.
            let activity = unsafe { JObject::from_raw(env, app.activity_as_ptr().cast()) };
            f(env, &activity)
        })
    });
    result.ok()
}

fn with_window<T>(
    f: impl FnOnce(&mut Env<'_>, &JObject<'_>) -> jni::errors::Result<T>,
) -> Option<T> {
    with_activity(|env, activity| {
        let window = env.call_method(
            activity,
            jni_str!("getWindow"),
            jni_sig!("()Landroid/view/Window;"),
            &[],
        )?;
        f(env, &window.l()?)
    })
}

/// Insets covered by system bars, cutouts and keyboard, in physical pixels: left, top, right,
/// bottom. `None` before Android 11 (API 30), which does not force drawing under the bars.
pub(crate) fn insets() -> Option<[i32; 4]> {
    with_window(|env, window| {
        let view = env.call_method(
            window,
            jni_str!("getDecorView"),
            jni_sig!("()Landroid/view/View;"),
            &[],
        )?;
        let insets = env
            .call_method(
                &view.l()?,
                jni_str!("getRootWindowInsets"),
                jni_sig!("()Landroid/view/WindowInsets;"),
                &[],
            )?
            .l()?;
        if insets.is_null() {
            return Ok(None);
        }
        let class = jni_str!("android/view/WindowInsets$Type");
        let mut types = 0;
        for name in [
            jni_str!("systemBars"),
            jni_str!("displayCutout"),
            jni_str!("ime"),
        ] {
            types |= env.call_static_method(class, name, jni_sig!("()I"), &[])?.i()?;
        }
        let edges = env
            .call_method(
                &insets,
                jni_str!("getInsets"),
                jni_sig!("(I)Landroid/graphics/Insets;"),
                &[JValue::Int(types)],
            )?
            .l()?;
        let mut sides = [0; 4];
        for (side, name) in sides.iter_mut().zip([
            jni_str!("left"),
            jni_str!("top"),
            jni_str!("right"),
            jni_str!("bottom"),
        ]) {
            *side = env.get_field(&edges, name, jni_sig!(jint))?.i()?;
        }
        Ok(Some(sides))
    })
    .flatten()
}

/// Light themes get dark system bar icons. Requires Android 11 (API 30).
pub(crate) fn set_bar_appearance(dark: bool) {
    with_window(|env, window| {
        let controller = env
            .call_method(
                window,
                jni_str!("getInsetsController"),
                jni_sig!("()Landroid/view/WindowInsetsController;"),
                &[],
            )?
            .l()?;
        if controller.is_null() {
            return Ok(());
        }
        let appearance = if dark { 0 } else { LIGHT_BARS };
        env.call_method(
            &controller,
            jni_str!("setSystemBarsAppearance"),
            jni_sig!("(II)V"),
            &[JValue::Int(appearance), JValue::Int(LIGHT_BARS)],
        )?;
        Ok(())
    });
}
