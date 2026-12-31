//! Android notification channels and taps. `CpuiNotifications` owns the permission prompt.

#![allow(unsafe_code)] // JNI registration.

use std::sync::{Arc, Mutex, Weak};

use cpui::with_android_class;
use jni::objects::{JClass, JString};
use jni::sys::jint;
use jni::{Env, JValue, NativeMethod, jni_sig, jni_str, native_method};

use crate::shared::Shared;
use crate::{Error, Notification, Permission};

const CLASS: &str = "dev.cpui.CpuiNotifications";

// As on Apple platforms the latest center receives clicks, without extending its lifetime.
static CENTER: Mutex<Weak<Shared>> = Mutex::new(Weak::new());

fn center() -> Option<Arc<Shared>> {
    CENTER.lock().unwrap_or_else(|e| e.into_inner()).upgrade()
}

#[allow(deprecated)]
const CHANGED: NativeMethod = native_method! {
    static fn changed(state: jint) -> (),
};

fn changed<'local>(
    _env: &mut Env<'local>,
    _class: JClass<'local>,
    state: jint,
) -> jni::errors::Result<()> {
    if let Some(shared) = center() {
        shared.set_permission(match state {
            0 => Permission::Granted,
            1 => Permission::Denied,
            _ => Permission::Undetermined,
        });
    }
    Ok(())
}

#[allow(deprecated)]
const ACTIVATED: NativeMethod = native_method! {
    static fn activated(key: JString) -> bool,
};

fn activated<'local>(
    env: &mut Env<'local>,
    _class: JClass<'local>,
    key: JString<'local>,
) -> jni::errors::Result<bool> {
    let Some(shared) = center() else {
        return Ok(false);
    };
    shared.click(key.try_to_string(env)?);
    Ok(true)
}

pub(crate) struct Backend;

impl Backend {
    pub(crate) fn new(app_name: &str, shared: Arc<Shared>) -> Result<Self, Error> {
        with_android_class(CLASS, |env, activity, class| {
            // SAFETY: the two static declarations in CpuiNotifications match native_method!.
            unsafe { env.register_native_methods(class, &[CHANGED, ACTIVATED]) }?;
            let name = env.new_string(app_name)?;
            *CENTER.lock().unwrap_or_else(|e| e.into_inner()) = Arc::downgrade(&shared);
            env.call_static_method(
                class,
                jni_str!("install"),
                jni_sig!("(Ldev/cpui/CpuiActivity;Ljava/lang/String;)V"),
                &[JValue::Object(activity), JValue::Object(&name)],
            )?;
            Ok(Self)
        })
        .ok_or(Error::Unsupported)
    }

    pub(crate) fn send(&self, key: String, notification: Notification) -> Result<(), Error> {
        with_android_class(CLASS, |env, activity, class| {
            let key = env.new_string(key)?;
            let title = env.new_string(notification.title)?;
            let body = env.new_string(notification.body.unwrap_or_default())?;
            env.call_static_method(
                class,
                jni_str!("send"),
                jni_sig!((dev.cpui.CpuiActivity, JString, JString, JString, bool, bool) -> bool),
                &[
                    JValue::Object(activity),
                    JValue::Object(&key),
                    JValue::Object(&title),
                    JValue::Object(&body),
                    JValue::Bool(notification.silent),
                    JValue::Bool(notification.show_in_front),
                ],
            )?
            .z()
        })
        .ok_or_else(|| Error::Unavailable("Android notification service".into()))?
        .then_some(())
        .ok_or(Error::Denied)
    }

    pub(crate) fn remove(&self, key: &str) {
        with_android_class(CLASS, |env, activity, class| {
            let key = env.new_string(key)?;
            env.call_static_method(
                class,
                jni_str!("remove"),
                jni_sig!("(Ldev/cpui/CpuiActivity;Ljava/lang/String;)V"),
                &[JValue::Object(activity), JValue::Object(&key)],
            )?;
            Ok(())
        });
    }

    pub(crate) fn clear(&self) {
        with_android_class(CLASS, |env, activity, class| {
            env.call_static_method(
                class,
                jni_str!("clear"),
                jni_sig!("(Ldev/cpui/CpuiActivity;)V"),
                &[JValue::Object(activity)],
            )?;
            Ok(())
        });
    }

    pub(crate) fn request_permission(&self) {
        with_android_class(CLASS, |env, activity, class| {
            env.call_static_method(
                class,
                jni_str!("request"),
                jni_sig!("(Ldev/cpui/CpuiActivity;)V"),
                &[JValue::Object(activity)],
            )?;
            Ok(())
        });
    }
}
