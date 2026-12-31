//! Storage Access Framework. The UI thread hands back URIs only; the caller opens them.

#![allow(unsafe_code)] // JNI registration and borrowing a descriptor from Android.

use std::fs::File;
use std::io;
use std::os::fd::BorrowedFd;

use cpui::{FileDialog, FileDialogKind, with_android_class};
use jni::objects::{JClass, JObjectArray, JString};
use jni::refs::{IntoAuto, Reference};
use jni::{Env, JValue, NativeMethod, jni_sig, jni_str, native_method};

use super::{Document, Outcome, complete};

const CLASS: &str = "dev.cpui.CpuiDocuments";

#[allow(deprecated)] // native_method! calls fetch_update
const PICKED: NativeMethod = native_method! {
    static fn picked(uris: JString[], folder: bool, readable: bool, writable: bool) -> (),
};

fn picked<'local>(
    env: &mut Env<'local>,
    _class: JClass<'local>,
    uris: JObjectArray<'local, JString<'local>>,
    folder: bool,
    readable: bool,
    writable: bool,
) -> jni::errors::Result<()> {
    let mut read = || -> jni::errors::Result<Outcome> {
        if uris.is_null() {
            return Ok(Outcome::Unavailable);
        }
        let count = uris.len(env)?;
        if count == 0 {
            return Ok(Outcome::Cancelled);
        }
        let mut files = Vec::with_capacity(count);
        for index in 0..count {
            let uri = uris.get_element(env, index)?.auto();
            files.push(Document {
                uri: uri.try_to_string(env)?,
                folder,
                readable,
                writable,
            });
        }
        Ok(Outcome::Chosen(files))
    };
    complete(read().unwrap_or(Outcome::Unavailable));
    Ok(())
}

pub(super) fn show(dialog: &FileDialog) -> bool {
    let kind = match dialog.kind {
        FileDialogKind::OpenFile => 0,
        FileDialogKind::OpenFiles => 1,
        FileDialogKind::SaveFile => 2,
        FileDialogKind::OpenFolder => 3,
        _ => return false,
    };
    with_android_class(CLASS, |env, activity, class| {
        // SAFETY: CpuiDocuments declares the same static method and signature.
        unsafe { env.register_native_methods(class, &[PICKED]) }?;
        let count = dialog.filters.iter().map(|f| f.extensions.len()).sum();
        let types = JObjectArray::<JString>::new(env, count, JString::null())?;
        for (i, extension) in dialog.filters.iter().flat_map(|f| &f.extensions).enumerate() {
            let value = env.new_string(extension)?.auto();
            types.set_element(env, i, &*value)?;
        }
        let name = env.new_string(dialog.file_name.as_deref().unwrap_or_default())?;
        env.call_static_method(
            class,
            jni_str!("show"),
            jni_sig!("(Ldev/cpui/CpuiActivity;ILjava/lang/String;[Ljava/lang/String;)V"),
            &[
                JValue::Object(activity),
                JValue::Int(kind),
                JValue::Object(&name),
                JValue::Object(&types),
            ],
        )?;
        Ok(())
    })
    .is_some()
}

fn unavailable() -> io::Error {
    io::Error::other("cannot access the Android document")
}

pub(super) fn file<T>(
    uri: &str,
    write: bool,
    use_file: impl FnOnce(&mut File) -> io::Result<T>,
) -> io::Result<T> {
    with_android_class(CLASS, |env, activity, class| {
        let uri = env.new_string(uri)?;
        let parcel = env
            .call_static_method(
                class,
                jni_str!("open"),
                jni_sig!(
                    (android.content.Context, JString, bool) -> android.os.ParcelFileDescriptor
                ),
                &[
                    JValue::Object(activity),
                    JValue::Object(&uri),
                    JValue::Bool(write),
                ],
            )?
            .l()?;
        if parcel.is_null() {
            return Ok(Err(unavailable()));
        }
        let raw = env.call_method(&parcel, jni_str!("getFd"), jni_sig!("()I"), &[])?.i()?;
        // Detaching the original would signal the end of the transfer before the first byte.
        let result = if raw < 0 {
            Err(unavailable())
        } else {
            // SAFETY: the parcel owns the open descriptor until finish.
            let fd = unsafe { BorrowedFd::borrow_raw(raw) };
            fd.try_clone_to_owned().and_then(|fd| use_file(&mut File::from(fd)))
        };
        env.call_static_method(
            class,
            jni_str!("finish"),
            jni_sig!("(Landroid/os/ParcelFileDescriptor;Z)V"),
            &[JValue::Object(&parcel), JValue::Bool(result.is_ok())],
        )?;
        Ok(result)
    })
    .ok_or_else(unavailable)?
}

pub(super) fn display_name(doc: &Document) -> io::Result<String> {
    with_android_class(CLASS, |env, activity, class| {
        let uri = env.new_string(&doc.uri)?;
        let result = env
            .call_static_method(
                class,
                jni_str!("displayName"),
                jni_sig!("(Landroid/content/Context;Ljava/lang/String;Z)Ljava/lang/String;"),
                &[
                    JValue::Object(activity),
                    JValue::Object(&uri),
                    JValue::Bool(doc.folder),
                ],
            )?
            .l()?;
        env.cast_local::<JString>(result)?.try_to_string(env)
    })
    .ok_or_else(unavailable)
}

pub(super) fn create(tree: &Document, name: &str, mime: &str) -> io::Result<Document> {
    with_android_class(CLASS, |env, activity, class| {
        let folder = env.new_string(&tree.uri)?;
        let name = env.new_string(name)?;
        let mime = env.new_string(mime)?;
        let result = env
            .call_static_method(
                class,
                jni_str!("create"),
                jni_sig!((android.content.Context, JString, JString, JString) -> JString),
                &[
                    JValue::Object(activity),
                    JValue::Object(&folder),
                    JValue::Object(&name),
                    JValue::Object(&mime),
                ],
            )?
            .l()?;
        let uri = env.cast_local::<JString>(result)?.try_to_string(env)?;
        Ok(Document {
            uri,
            folder: false,
            readable: tree.readable,
            writable: tree.writable,
        })
    })
    .ok_or_else(unavailable)
}
