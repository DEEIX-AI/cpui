//! Application state snapshots across module reloads.

use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};

/// State of a hosted app that survives a module reload.
///
/// Implement it for the app struct when state should carry over. The bytes are opaque to the
/// host; `load` receives the bytes the previous module's `save` returned and can migrate older
/// versions. Returning `Err` makes the harness start a fresh app and log the reason.
///
/// # Examples
///
/// ```
/// use cpui_view::Snapshot;
///
/// #[derive(Default)]
/// struct Counter {
///     count: u32,
/// }
///
/// impl Snapshot for Counter {
///     fn save(&self) -> Vec<u8> {
///         let mut bytes = vec![1];
///         bytes.extend(self.count.to_le_bytes());
///         bytes
///     }
///
///     fn load(bytes: &[u8]) -> Result<Self, String> {
///         match bytes {
///             [1, rest @ ..] if rest.len() == 4 => {
///                 let mut count = [0; 4];
///                 count.copy_from_slice(rest);
///                 Ok(Counter { count: u32::from_le_bytes(count) })
///             }
///             _ => Err("unsupported counter snapshot".into()),
///         }
///     }
/// }
///
/// let saved = Counter { count: 7 }.save();
/// assert_eq!(Counter::load(&saved).unwrap().count, 7);
/// ```
pub trait Snapshot: Sized {
    /// Serializes the state.
    fn save(&self) -> Vec<u8>;
    /// Restores or migrates state from an earlier module.
    fn load(bytes: &[u8]) -> Result<Self, String>;
}

/// Encodes an app state with serde and bincode for `#[cpui::hmr(snapshot = serde)]`.
///
/// Bincode is positional and not self-describing: changing fields in ways that keep the same
/// byte layout can restore wrong values. Use a custom [`Snapshot`] when the state schema changes
/// between reloads.
#[doc(hidden)]
pub fn save_serde<T: Serialize>(value: &T) -> Vec<u8> {
    match bincode::serde::encode_to_vec(value, bincode::config::standard()) {
        Ok(bytes) => bytes,
        Err(error) => {
            eprintln!("cpui-view: could not save app snapshot: {error}");
            Vec::new()
        }
    }
}

/// Restores an app state encoded by [`save_serde`], or builds a fresh one with `init` when there
/// are no bytes or loading fails. A failure is logged and does not stop the new module.
#[doc(hidden)]
pub fn load_serde_or_init<T: DeserializeOwned>(
    bytes: Option<&[u8]>,
    init: impl FnOnce() -> T,
) -> T {
    let Some(bytes) = bytes else {
        return init();
    };
    match bincode::serde::decode_from_slice::<T, _>(
        bytes,
        bincode::config::standard().with_limit::<{ crate::protocol::MAX_MESSAGE_BYTES }>(),
    ) {
        Ok((value, consumed)) if consumed == bytes.len() => value,
        Ok(_) => {
            eprintln!("cpui-view: state snapshot had trailing bytes; starting fresh");
            init()
        }
        Err(error) => {
            eprintln!("cpui-view: state snapshot could not be restored: {error}; starting fresh");
            init()
        }
    }
}

/// Restores `S` from `bytes`, or builds a fresh one with `init` when there are no bytes or loading
/// fails. A failure is logged and does not stop the new module.
pub fn load_or_init<S: Snapshot>(bytes: Option<&[u8]>, init: impl FnOnce() -> S) -> S {
    match bytes {
        Some(bytes) => match S::load(bytes) {
            Ok(state) => state,
            Err(error) => {
                eprintln!(
                    "cpui-view: state snapshot could not be restored: {error}; starting fresh"
                );
                init()
            }
        },
        None => init(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Value(u32);

    impl Snapshot for Value {
        fn save(&self) -> Vec<u8> {
            self.0.to_le_bytes().to_vec()
        }

        fn load(bytes: &[u8]) -> Result<Self, String> {
            let bytes: [u8; 4] = bytes.try_into().map_err(|_| "bad value".to_owned())?;
            Ok(Value(u32::from_le_bytes(bytes)))
        }
    }

    #[test]
    fn load_or_init_restores_or_falls_back() {
        let restored = load_or_init(Some(&7u32.to_le_bytes()), || Value(0));
        assert_eq!(restored.0, 7);
        let fresh = load_or_init::<Value>(None, || Value(3));
        assert_eq!(fresh.0, 3);
        let fallback = load_or_init(Some(b"bad"), || Value(9));
        assert_eq!(fallback.0, 9);
    }

    #[derive(Debug, PartialEq, Serialize, Deserialize)]
    struct State {
        count: u32,
        name: String,
    }

    #[test]
    fn serde_helpers_round_trip_and_fall_back() {
        let state = State {
            count: 7,
            name: "demo".into(),
        };
        let bytes = save_serde(&state);
        assert_eq!(
            load_serde_or_init(Some(&bytes), || State {
                count: 0,
                name: "fresh".into()
            }),
            state
        );
        let fresh = load_serde_or_init::<State>(None, || State {
            count: 3,
            name: "new".into(),
        });
        assert_eq!(
            fresh,
            State {
                count: 3,
                name: "new".into()
            }
        );
        let fallback = load_serde_or_init(Some(b"bad"), || State {
            count: 9,
            name: "fallback".into(),
        });
        assert_eq!(
            fallback,
            State {
                count: 9,
                name: "fallback".into()
            }
        );
        let mut trailing = bytes.clone();
        trailing.push(0);
        let trailing_fallback = load_serde_or_init(Some(&trailing), || State {
            count: 11,
            name: "fresh".into(),
        });
        assert_eq!(
            trailing_fallback,
            State {
                count: 11,
                name: "fresh".into()
            }
        );
    }
}

const MAGIC: [u8; 8] = *b"CPUIVIEW";
const VERSION: u32 = 3;

#[derive(Serialize, Deserialize)]
pub(crate) struct Envelope {
    magic: [u8; 8],
    version: u32,
    app: Option<Vec<u8>>,
    windows: Vec<(u64, Vec<u8>)>,
}

pub(crate) fn encode_envelope(app: Option<Vec<u8>>, windows: Vec<(u64, Vec<u8>)>) -> Vec<u8> {
    crate::protocol::encode(&Envelope {
        magic: MAGIC,
        version: VERSION,
        app,
        windows,
    })
}

pub(crate) struct Decoded {
    pub(crate) app: Option<Vec<u8>>,
    pub(crate) windows: Vec<(u64, Vec<u8>)>,
}

pub(crate) fn decode_envelope(bytes: &[u8]) -> Option<Decoded> {
    if bytes.is_empty() {
        return Some(Decoded {
            app: None,
            windows: Vec::new(),
        });
    }
    let envelope: Envelope = crate::protocol::decode(bytes).ok()?;
    (envelope.magic == MAGIC && envelope.version == VERSION).then_some(Decoded {
        app: envelope.app,
        windows: envelope.windows,
    })
}
