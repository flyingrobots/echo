// SPDX-License-Identifier: Apache-2.0
// © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>

//! WASM boundary for the Echo deterministic simulation engine.
//!
//! This crate provides `wasm-bindgen` exports that delegate to a [`KernelPort`]
//! implementation. The boundary is app-agnostic: any kernel that implements
//! the trait can be installed via [`install_kernel`].
//!
//! # ABI Contract (v7)
//!
//! All exports return CBOR-encoded bytes wrapped in a success/error envelope:
//! - Success: `{ "ok": true, ...response_fields }`
//! - Error:   `{ "ok": false, "code": u32, "message": string }`
//!
//! See [`echo_wasm_abi::kernel_port`] for the full type definitions.
//!
//! # Initialization
//!
//! The host must call [`init`] (or install a kernel via [`install_kernel`])
//! before using any other export. Calling exports before initialization
//! returns a structured error (no panics).
// wasm_bindgen generates unsafe glue code; allow unsafe in this crate.
#![allow(unsafe_code)]

use js_sys::Uint8Array;
use wasm_bindgen::prelude::*;
use wasm_bindgen::JsValue;

use echo_wasm_abi::kernel_port::{
    self, AbiError, DispatchOpticIntentRequest, ErrEnvelope, KernelPort, ObservationRequest,
    ObserveOpticRequest, OkEnvelope, OpticIntentPayload, SettlementRequest,
    TrustedKernelControlPort,
};
#[cfg(feature = "engine")]
use echo_wasm_abi::kernel_port::{HeadInfo, WorldlineId};
use echo_wasm_abi::{unpack_control_intent_v1, unpack_intent_v1, CONTROL_INTENT_V1_OP_ID};

use std::cell::RefCell;

/// Temporary downstream gate scaffold for WARP DRIVE G2b.
///
/// This module is not Echo's filesystem contract. It is an explicit,
/// non-default native-embedding fixture that lets WARP DRIVE prove that normal
/// file bytes can come back through Echo's existing query-observation ABI.
#[cfg(all(feature = "engine", feature = "experimental-warp-drive-g2b"))]
#[doc(hidden)]
pub mod experimental_warp_drive_g2b {
    /// Temporary query id for the G2b head projection.
    ///
    /// The value is namespaced by this experimental feature and must not be
    /// treated as a stable Echo operation id.
    pub const HEAD_QUERY_ID: u32 = 0x5744_4732;

    /// Temporary query vars for the G2b head projection.
    ///
    /// This intentionally names a projection, not a POSIX path. Paths are
    /// WARP DRIVE membrane concerns; Echo observes projection identities.
    pub const HEAD_QUERY_VARS: &[u8] = b"{\"projection\":\"g2b-head\",\"version\":1}";
}

/// Trusted-host text edit demo. Off by default; see the module docs.
#[cfg(feature = "trusted-edit-host")]
pub mod trusted_edit_host;

/// Commits `before` -> `after` through one scheduler tick and returns the
/// receipt summary and the atom Echo then holds. This witnesses a committing
/// tick on wasm32.
///
/// # Errors
///
/// Returns the failing host step as a JS string.
#[cfg(feature = "trusted-edit-host")]
#[wasm_bindgen]
pub fn witness_committing_tick(before: &str, after: &str) -> Result<JsValue, JsValue> {
    let (receipt, atom) = trusted_edit_host::commit_one_edit(before.as_bytes(), after.as_bytes())
        .map_err(|error| JsValue::from_str(&error.to_string()))?;
    let object = js_sys::Object::new();
    let set = |key: &str, value: JsValue| {
        // Setting a property on a fresh plain object cannot fail.
        let _ = js_sys::Reflect::set(&object, &JsValue::from_str(key), &value);
    };
    set("posture", JsValue::from_str(&receipt.posture));
    set("commitId", JsValue::from_str(&receipt.commit_id));
    set(
        "stateRootBefore",
        JsValue::from_str(&receipt.state_root_before),
    );
    set(
        "stateRootAfter",
        JsValue::from_str(&receipt.state_root_after),
    );
    set(
        "worldlineTickAfter",
        JsValue::from_f64(f64::from(
            u32::try_from(receipt.worldline_tick_after).unwrap_or(u32::MAX),
        )),
    );
    set("atom", JsValue::from_str(&String::from_utf8_lossy(&atom)));
    Ok(object.into())
}

#[cfg(feature = "trusted-edit-host")]
mod trusted_edit_exports {
    use std::cell::RefCell;

    use js_sys::{Array, Object, Reflect};
    use wasm_bindgen::prelude::*;

    use crate::trusted_edit_host::{Basis, Committed, EditSession, Receipt, Refusal};

    thread_local! {
        static SESSIONS: RefCell<Vec<Option<EditSession>>> = const { RefCell::new(Vec::new()) };
    }

    fn set(object: &Object, key: &str, value: impl Into<JsValue>) {
        // Setting a property on a fresh plain object cannot fail.
        let _ = Reflect::set(object, &JsValue::from_str(key), &value.into());
    }

    fn receipt_object(receipt: &Receipt) -> Object {
        let object = Object::new();
        set(&object, "posture", receipt.posture.as_str());
        set(&object, "commitId", receipt.commit_id.as_str());
        set(
            &object,
            "stateRootBefore",
            receipt.state_root_before.as_str(),
        );
        set(&object, "stateRootAfter", receipt.state_root_after.as_str());
        #[allow(clippy::cast_precision_loss)]
        set(
            &object,
            "worldlineTickAfter",
            receipt.worldline_tick_after as f64,
        );
        object
    }

    #[allow(clippy::cast_precision_loss)]
    fn committed_object(done: &Committed) -> Object {
        let object = Object::new();
        set(&object, "receipt", receipt_object(&done.receipt));
        set(&object, "basisBefore", basis_object(&done.basis_before));
        set(&object, "basisAfter", basis_object(&done.basis_after));
        set(&object, "start", done.start as f64);
        set(&object, "end", done.end as f64);
        set(&object, "inserted", done.inserted as f64);
        object
    }

    fn basis_object(basis: &Basis) -> Object {
        let object = Object::new();
        set(&object, "digest", basis.digest.as_str());
        #[allow(clippy::cast_precision_loss)]
        set(&object, "worldlineTick", basis.worldline_tick as f64);
        object
    }

    /// Reads `{digest, worldlineTick}`; anything else is no known basis.
    fn parse_basis(value: &JsValue) -> Option<Basis> {
        let digest = Reflect::get(value, &JsValue::from_str("digest"))
            .ok()?
            .as_string()?;
        let tick = Reflect::get(value, &JsValue::from_str("worldlineTick"))
            .ok()?
            .as_f64()?;
        let in_range = tick.is_finite()
            && tick.fract() == 0.0
            && (0.0..=9_007_199_254_740_991.0).contains(&tick);
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        in_range.then_some(Basis {
            digest,
            worldline_tick: tick as u64,
        })
    }

    fn refusal_object(refusal: &Refusal) -> Object {
        let object = Object::new();
        set(&object, "kind", refusal.kind());
        set(&object, "message", refusal.to_string());
        object
    }

    fn outcome(ok: bool, key: &str, value: Object) -> JsValue {
        let object = Object::new();
        set(&object, "ok", ok);
        set(&object, key, value);
        object.into()
    }

    /// A whole number within `0..=u32::MAX`, or `None`. JS numbers are never
    /// truncated or wrapped into an offset.
    fn offset(value: f64) -> Option<usize> {
        let in_range = value.is_finite()
            && value.fract() == 0.0
            && (0.0..=f64::from(u32::MAX)).contains(&value);
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        in_range.then_some(value as usize)
    }

    fn with_session<T>(handle: u32, f: impl FnOnce(&mut EditSession) -> T) -> Result<T, JsValue> {
        SESSIONS.with(|sessions| {
            let mut sessions = sessions.borrow_mut();
            sessions
                .get_mut(handle as usize)
                .and_then(Option::as_mut)
                .map(f)
                .ok_or_else(|| JsValue::from_str("unknown or closed handle"))
        })
    }

    /// Opens a trusted-host editing session over `text` and returns its
    /// handle. State lives in memory until [`edit_close`] or page unload.
    ///
    /// # Errors
    ///
    /// Returns a string for oversized text or a failed Echo step.
    #[wasm_bindgen]
    pub fn edit_open(text: &str) -> Result<u32, JsValue> {
        let session =
            EditSession::open(text).map_err(|error| JsValue::from_str(&error.to_string()))?;
        SESSIONS.with(|sessions| {
            let mut sessions = sessions.borrow_mut();
            sessions.push(Some(session));
            u32::try_from(sessions.len() - 1).map_err(|_| JsValue::from_str("too many sessions"))
        })
    }

    /// Closes a session and drops its state. Closing twice is harmless.
    #[wasm_bindgen]
    pub fn edit_close(handle: u32) {
        SESSIONS.with(|sessions| {
            if let Some(slot) = sessions.borrow_mut().get_mut(handle as usize) {
                *slot = None;
            }
        });
    }

    /// Proposes replacing bytes `start..end` of the text named by `basis`
    /// with `replacement`. Resolves to `{ok: true, committed}` with Echo's
    /// receipt and the new basis, or `{ok: false, refusal: {kind, message}}`.
    /// The text is unchanged on refusal.
    ///
    /// # Errors
    ///
    /// Throws only for a bad handle. Offsets that are not whole numbers in `0..=4294967295` are refused as `bad_range`.
    #[wasm_bindgen]
    pub fn edit_propose(
        handle: u32,
        basis: &JsValue,
        start: f64,
        end: f64,
        replacement: &str,
    ) -> Result<JsValue, JsValue> {
        with_session(handle, |session| {
            let (Some(start), Some(end)) = (offset(start), offset(end)) else {
                return outcome(false, "refusal", refusal_object(&Refusal::BadOffset));
            };
            let Some(basis) = parse_basis(basis) else {
                return outcome(false, "refusal", refusal_object(&Refusal::UnknownBasis));
            };
            match session.propose(&basis, start, end, replacement) {
                Ok(done) => outcome(true, "committed", committed_object(&done)),
                Err(refusal) => outcome(false, "refusal", refusal_object(&refusal)),
            }
        })
    }

    /// Reads up to `limit` bytes of the text Echo holds, from byte `offset`.
    /// Returns `{ok: true, view: {basis, text, offset, truncated, totalLen}}`
    /// or `{ok: false, refusal}`.
    ///
    /// # Errors
    ///
    /// Throws only for a bad handle.
    #[wasm_bindgen]
    #[allow(clippy::cast_precision_loss)]
    pub fn edit_read(handle: u32, from: f64, limit: f64) -> Result<JsValue, JsValue> {
        with_session(handle, |session| {
            let (Some(from), Some(limit)) = (offset(from), offset(limit)) else {
                return outcome(false, "refusal", refusal_object(&Refusal::BadOffset));
            };
            match session.read(from, limit) {
                Ok(view) => {
                    let object = Object::new();
                    set(&object, "basis", basis_object(&view.basis));
                    set(&object, "text", view.text.as_str());
                    set(&object, "offset", view.offset as f64);
                    set(&object, "truncated", view.truncated);
                    set(&object, "totalLen", view.total_len as f64);
                    outcome(true, "view", object)
                }
                Err(refusal) => outcome(false, "refusal", refusal_object(&refusal)),
            }
        })
    }

    /// Lists the receipts of every committed edit, oldest first.
    ///
    /// # Errors
    ///
    /// Throws only for a bad handle.
    #[wasm_bindgen]
    pub fn edit_history(handle: u32) -> Result<Array, JsValue> {
        with_session(handle, |session| {
            session
                .history()
                .iter()
                .map(|done| JsValue::from(committed_object(done)))
                .collect::<Array>()
        })
    }
}

// ---------------------------------------------------------------------------
// Kernel storage (module-scoped, single-threaded WASM)
// ---------------------------------------------------------------------------

thread_local! {
    static KERNEL: RefCell<Option<InstalledKernel>> = const { RefCell::new(None) };
}

enum InstalledKernel {
    App(Box<dyn KernelPort>),
    Trusted(Box<dyn TrustedKernelControlPort>),
}

impl InstalledKernel {
    fn kernel(&self) -> &dyn KernelPort {
        match self {
            Self::App(kernel) => kernel.as_ref(),
            Self::Trusted(kernel) => kernel.as_ref(),
        }
    }

    fn kernel_mut(&mut self) -> &mut dyn KernelPort {
        match self {
            Self::App(kernel) => kernel.as_mut(),
            Self::Trusted(kernel) => kernel.as_mut(),
        }
    }

    fn trusted_mut(&mut self) -> Option<&mut dyn TrustedKernelControlPort> {
        match self {
            Self::App(_) => None,
            Self::Trusted(kernel) => Some(kernel.as_mut()),
        }
    }
}

/// Install a kernel implementation into the WASM boundary.
///
/// This is the app-agnostic injection point. Call this from your app's
/// initialization code (or from [`init`] for the default engine kernel).
///
/// # Panics
///
/// Does not panic. Replaces any previously installed kernel.
pub fn install_kernel(kernel: Box<dyn KernelPort>) {
    KERNEL.with(|cell| {
        *cell.borrow_mut() = Some(InstalledKernel::App(kernel));
    });
}

/// Install a trusted runtime-owner kernel implementation into the WASM boundary.
///
/// Application adapters should use [`install_kernel`] or only receive app-safe
/// exports. Host/runtime-owner adapters that own scheduler lifecycle may install
/// this trusted boundary and call [`dispatch_control_intent_trusted`].
///
/// # Panics
///
/// Does not panic. Replaces any previously installed kernel.
pub fn install_trusted_kernel(kernel: Box<dyn TrustedKernelControlPort>) {
    KERNEL.with(|cell| {
        *cell.borrow_mut() = Some(InstalledKernel::Trusted(kernel));
    });
}

/// Dispatch intent bytes through the installed kernel and return a CBOR
/// success/error envelope as raw bytes.
///
/// This is the native Rust equivalent of the `dispatch_intent` WASM export. It
/// keeps generated-contract smoke tests off `js_sys::Uint8Array` while
/// exercising the same installed-kernel envelope contract.
pub fn dispatch_intent_cbor(intent_bytes: &[u8]) -> Vec<u8> {
    encode_result_bytes(with_kernel(|k| {
        dispatch_application_intent(k, intent_bytes)
    }))
}

/// Observe through the installed kernel and return a CBOR success/error
/// envelope as raw bytes.
///
/// `request_bytes` must decode as canonical-CBOR [`ObservationRequest`]. This
/// mirrors the `observe` WASM export without requiring JavaScript bindings in
/// native tests.
pub fn observe_cbor(request_bytes: &[u8]) -> Vec<u8> {
    let request = match echo_wasm_abi::decode_cbor::<ObservationRequest>(request_bytes) {
        Ok(request) => request,
        Err(err) => {
            return encode_err_bytes(&AbiError {
                code: kernel_port::error_codes::INVALID_PAYLOAD,
                message: format!("invalid observation request payload: {err}"),
            })
        }
    };
    encode_result_bytes(with_kernel_ref(|k| k.observe(request)))
}

/// Return installed registry metadata as a CBOR success/error envelope.
///
/// This is the native Rust equivalent of the `get_registry_info` WASM export.
pub fn get_registry_info_cbor() -> Vec<u8> {
    encode_result_bytes(with_kernel_ref(|k| Ok(k.registry_info())))
}

/// Dispatch a privileged control intent through the trusted runtime boundary.
///
/// `control_intent_bytes` must be a packed `ControlIntentV1` EINT envelope. This
/// is the native Rust equivalent of the `dispatch_control_intent_trusted` WASM
/// export and is intentionally separate from application `dispatch_intent`.
pub fn dispatch_control_intent_trusted_cbor(control_intent_bytes: &[u8]) -> Vec<u8> {
    let control = match unpack_control_intent_v1(control_intent_bytes) {
        Ok(control) => control,
        Err(err) => {
            return encode_err_bytes(&AbiError {
                code: kernel_port::error_codes::INVALID_PAYLOAD,
                message: format!("invalid trusted control intent payload: {err}"),
            })
        }
    };
    encode_result_bytes(with_trusted_kernel(|k| {
        k.dispatch_control_intent_trusted(control)
    }))
}

/// Remove any installed kernel from the WASM boundary.
#[cfg(feature = "engine")]
fn clear_kernel() {
    KERNEL.with(|cell| {
        *cell.borrow_mut() = None;
    });
}

/// Run a closure with a mutable reference to the installed kernel.
///
/// Returns an [`AbiError`] with code [`NOT_INITIALIZED`](kernel_port::error_codes::NOT_INITIALIZED)
/// if no kernel has been installed.
fn with_kernel<F, R>(f: F) -> Result<R, AbiError>
where
    F: FnOnce(&mut dyn KernelPort) -> Result<R, AbiError>,
{
    KERNEL.with(|cell| {
        let mut borrow = cell.borrow_mut();
        let kernel = borrow.as_mut().ok_or_else(|| AbiError {
            code: kernel_port::error_codes::NOT_INITIALIZED,
            message: "kernel not initialized; call init() first".into(),
        })?;
        f(kernel.kernel_mut())
    })
}

/// Run a closure with an immutable reference to the installed kernel.
fn with_kernel_ref<F, R>(f: F) -> Result<R, AbiError>
where
    F: FnOnce(&dyn KernelPort) -> Result<R, AbiError>,
{
    KERNEL.with(|cell| {
        let borrow = cell.borrow();
        let kernel = borrow.as_ref().ok_or_else(|| AbiError {
            code: kernel_port::error_codes::NOT_INITIALIZED,
            message: "kernel not initialized; call init() first".into(),
        })?;
        f(kernel.kernel())
    })
}

/// Run a closure with a mutable reference to the trusted runtime boundary.
fn with_trusted_kernel<F, R>(f: F) -> Result<R, AbiError>
where
    F: FnOnce(&mut dyn TrustedKernelControlPort) -> Result<R, AbiError>,
{
    KERNEL.with(|cell| {
        let mut borrow = cell.borrow_mut();
        let kernel = borrow.as_mut().ok_or_else(|| AbiError {
            code: kernel_port::error_codes::NOT_INITIALIZED,
            message: "kernel not initialized; call init() first".into(),
        })?;
        let trusted = kernel.trusted_mut().ok_or_else(|| AbiError {
            code: kernel_port::error_codes::NOT_SUPPORTED,
            message: "trusted runtime control is not installed".into(),
        })?;
        f(trusted)
    })
}

fn validate_application_intent_bytes(intent_bytes: &[u8]) -> Result<(), AbiError> {
    let (op_id, _) = unpack_intent_v1(intent_bytes).map_err(|error| AbiError {
        code: kernel_port::error_codes::INVALID_INTENT,
        message: format!(
            "malformed EINT envelope ({} bytes): {error}",
            intent_bytes.len()
        ),
    })?;

    if op_id == CONTROL_INTENT_V1_OP_ID {
        return Err(AbiError {
            code: kernel_port::error_codes::FORBIDDEN_CONTROL_INTENT,
            message: "application dispatch cannot carry scheduler control intents".into(),
        });
    }

    Ok(())
}

fn dispatch_application_intent(
    kernel: &mut dyn KernelPort,
    intent_bytes: &[u8],
) -> Result<kernel_port::DispatchResponse, AbiError> {
    validate_application_intent_bytes(intent_bytes)?;
    kernel.dispatch_intent(intent_bytes)
}

fn validate_application_optic_intent_request(
    request: &DispatchOpticIntentRequest,
) -> Result<(), AbiError> {
    match &request.payload {
        OpticIntentPayload::EintV1 { bytes } => validate_application_intent_bytes(bytes),
    }
}

fn dispatch_optic_intent_result(
    request_bytes: &[u8],
) -> Result<kernel_port::IntentDispatchResult, AbiError> {
    let request =
        echo_wasm_abi::decode_cbor::<DispatchOpticIntentRequest>(request_bytes).map_err(|err| {
            AbiError {
                code: kernel_port::error_codes::INVALID_PAYLOAD,
                message: format!("invalid optic dispatch request payload: {err}"),
            }
        })?;
    validate_application_optic_intent_request(&request)?;
    with_kernel(|k| k.dispatch_optic_intent(request))
}

// ---------------------------------------------------------------------------
// CBOR envelope encoding
// ---------------------------------------------------------------------------

/// Encode a successful result as a CBOR Uint8Array with `{ ok: true, ...data }`.
fn encode_ok<T: serde::Serialize>(value: &T) -> Uint8Array {
    bytes_to_uint8array(&encode_ok_bytes(value))
}

fn encode_ok_bytes<T: serde::Serialize>(value: &T) -> Vec<u8> {
    let envelope = OkEnvelope::new(value);
    match echo_wasm_abi::encode_cbor(&envelope) {
        Ok(bytes) => bytes,
        Err(_) => encode_err_raw_bytes(
            kernel_port::error_codes::CODEC_ERROR,
            "failed to encode response",
        ),
    }
}

/// Encode an error as a CBOR Uint8Array with `{ ok: false, code, message }`.
fn encode_err(err: &AbiError) -> Uint8Array {
    bytes_to_uint8array(&encode_err_bytes(err))
}

fn encode_err_bytes(err: &AbiError) -> Vec<u8> {
    encode_err_raw_bytes(err.code, &err.message)
}

/// Low-level error encoding that cannot itself fail (falls back to empty array).
fn encode_err_raw(code: u32, message: &str) -> Uint8Array {
    bytes_to_uint8array(&encode_err_raw_bytes(code, message))
}

fn encode_err_raw_bytes(code: u32, message: &str) -> Vec<u8> {
    let envelope = ErrEnvelope::new(code, message.into());
    echo_wasm_abi::encode_cbor(&envelope).unwrap_or_default()
}

/// Encode a `Result<T, AbiError>` into a CBOR Uint8Array envelope.
fn encode_result<T: serde::Serialize>(result: Result<T, AbiError>) -> Uint8Array {
    match result {
        Ok(ref val) => encode_ok(val),
        Err(ref err) => encode_err(err),
    }
}

fn encode_result_bytes<T: serde::Serialize>(result: Result<T, AbiError>) -> Vec<u8> {
    match result {
        Ok(ref val) => encode_ok_bytes(val),
        Err(ref err) => encode_err_bytes(err),
    }
}

/// Helper to convert a byte slice into a JS `Uint8Array`.
///
/// WASM linear memory is 32-bit, so `bytes.len()` is guaranteed to fit in u32
/// on the target platform. On native (tests), we saturate to u32::MAX.
#[allow(clippy::cast_possible_truncation)]
fn bytes_to_uint8array(bytes: &[u8]) -> Uint8Array {
    let len = bytes.len().min(u32::MAX as usize) as u32;
    let arr = Uint8Array::new_with_length(len);
    arr.copy_from(bytes);
    arr
}

// ---------------------------------------------------------------------------
// WarpKernel: Engine-backed KernelPort (feature-gated)
// ---------------------------------------------------------------------------

#[cfg(feature = "engine")]
mod warp_kernel;

#[cfg(all(feature = "engine", not(target_arch = "wasm32")))]
pub use warp_kernel::{
    file_import::{FileImportAdapter, FileImportProposal},
    KernelInitError, WarpKernel,
};

#[cfg(feature = "engine")]
fn build_kernel_head<F>(make_kernel: F) -> Result<(warp_kernel::WarpKernel, HeadInfo), AbiError>
where
    F: FnOnce() -> Result<warp_kernel::WarpKernel, warp_kernel::KernelInitError>,
{
    match make_kernel() {
        Ok(kernel) => match kernel.current_head() {
            Ok(head) => Ok((kernel, head)),
            Err(err) => {
                clear_kernel();
                Err(err)
            }
        },
        Err(err) => {
            clear_kernel();
            Err(AbiError {
                code: kernel_port::error_codes::ENGINE_ERROR,
                message: format!("kernel initialization failed: {err}"),
            })
        }
    }
}

#[cfg(feature = "engine")]
fn init_with_factory<F>(make_kernel: F) -> Uint8Array
where
    F: FnOnce() -> Result<warp_kernel::WarpKernel, warp_kernel::KernelInitError>,
{
    match build_kernel_head(make_kernel) {
        Ok((kernel, head)) => {
            let envelope = OkEnvelope::new(&head);
            if let Ok(bytes) = echo_wasm_abi::encode_cbor(&envelope) {
                install_trusted_kernel(Box::new(kernel));
                bytes_to_uint8array(&bytes)
            } else {
                clear_kernel();
                encode_err_raw(
                    kernel_port::error_codes::CODEC_ERROR,
                    "failed to encode response",
                )
            }
        }
        Err(err) => encode_err(&err),
    }
}

// ---------------------------------------------------------------------------
// Native embedding surface (non-wasm-bindgen, feature = "engine")
// ---------------------------------------------------------------------------

/// State returned by [`init_embedded`] describing the freshly initialized kernel.
#[cfg(feature = "engine")]
pub struct EmbeddedHandle {
    /// The default worldline id to use when constructing observation requests.
    pub worldline_id: WorldlineId,
    /// Head info as of kernel initialization (tick 0, real hashes).
    pub head: HeadInfo,
}

/// Initialize the default engine kernel for native (non-WASM) embedding.
///
/// Creates a [`warp_kernel::WarpKernel`] backed by `warp-core`, installs it as
/// the module-scoped trusted kernel, and returns an [`EmbeddedHandle`] with the
/// default worldline id and initial head. After this call, [`observe_cbor`],
/// [`dispatch_intent_cbor`], and [`dispatch_control_intent_trusted_cbor`] are
/// all ready to use without a JavaScript host.
///
/// # Errors
///
/// Returns [`AbiError`] if kernel construction or the initial head observation
/// fails. Success replaces any previously installed module-scoped kernel. Failure
/// clears any previously installed module-scoped kernel through the same
/// initialization failure behavior as [`init`].
#[cfg(feature = "engine")]
pub fn init_embedded() -> Result<EmbeddedHandle, AbiError> {
    let (kernel, head) = build_kernel_head(warp_kernel::WarpKernel::new)?;
    let worldline_id = kernel.default_worldline_id();
    install_trusted_kernel(Box::new(kernel));
    Ok(EmbeddedHandle { worldline_id, head })
}

#[cfg(all(test, feature = "engine", not(feature = "experimental-warp-drive-g2b")))]
#[allow(clippy::expect_used, clippy::panic, clippy::unwrap_used)]
mod default_engine_tests {
    use super::*;
    use echo_wasm_abi::kernel_port::{
        error_codes, ObservationAt, ObservationCoordinate, ObservationFrame, ObservationProjection,
        ObservationRequest,
    };

    #[test]
    fn default_init_embedded_does_not_register_warp_drive_g2b_observer() {
        let handle = init_embedded().unwrap();
        let request = ObservationRequest::builtin_one_shot(
            ObservationCoordinate {
                worldline_id: handle.worldline_id,
                at: ObservationAt::Frontier,
            },
            ObservationFrame::QueryView,
            ObservationProjection::Query {
                query_id: 0x5744_4732,
                vars_bytes: b"{\"projection\":\"g2b-head\",\"version\":1}".to_vec(),
            },
        )
        .unwrap();

        let request_bytes = echo_wasm_abi::encode_cbor(&request).unwrap();
        let response_bytes = observe_cbor(&request_bytes);
        let error = echo_wasm_abi::decode_cbor::<ErrEnvelope>(&response_bytes).unwrap();
        assert_eq!(error.code, error_codes::UNSUPPORTED_QUERY);
    }
}

#[cfg(all(test, feature = "engine", feature = "experimental-warp-drive-g2b"))]
#[allow(clippy::expect_used, clippy::panic, clippy::unwrap_used)]
mod experimental_warp_drive_g2b_tests {
    use super::*;
    use echo_wasm_abi::kernel_port::{
        error_codes, ObservationArtifact, ObservationAt, ObservationCoordinate, ObservationFrame,
        ObservationPayload, ObservationProjection, ObservationRequest,
    };

    #[test]
    fn experimental_query_observer_returns_query_bytes() {
        let artifact = observe_g2b(experimental_warp_drive_g2b::HEAD_QUERY_VARS.to_vec()).unwrap();
        let ObservationPayload::QueryBytes { data } = artifact.payload else {
            panic!("expected QueryBytes payload");
        };
        let json = String::from_utf8(data).unwrap();
        assert!(json.contains("\"kind\":\"echo-projected-file\""));
        assert!(json.contains("\"gate\":\"G2b\""));
        assert!(json.contains("\"source\":\"echo-observation-payload\""));
        assert!(json.contains("\"projection_hash\""));
        for field in ["worldline", "frontier", "state_root", "projection_hash"] {
            assert_nonzero_hex64(field, json_string_value(&json, field));
        }
        assert!(!json.contains("/echo/head.json"));
        assert!(!json.contains("\"artifact_hash\""));
    }

    #[test]
    fn experimental_query_observer_rejects_invalid_vars() {
        let error = observe_g2b(b"{\"path\":\"/echo/head.json\"}".to_vec()).unwrap_err();
        // TODO: replace CODEC_ERROR with INVALID_QUERY_VARS once the ABI
        // exposes a more precise query-vars error code.
        assert_eq!(error.code, error_codes::CODEC_ERROR);
    }

    fn observe_g2b(vars_bytes: Vec<u8>) -> Result<ObservationArtifact, ErrEnvelope> {
        let handle = init_embedded().unwrap();
        let request = ObservationRequest::builtin_one_shot(
            ObservationCoordinate {
                worldline_id: handle.worldline_id,
                at: ObservationAt::Frontier,
            },
            ObservationFrame::QueryView,
            ObservationProjection::Query {
                query_id: experimental_warp_drive_g2b::HEAD_QUERY_ID,
                vars_bytes,
            },
        )
        .unwrap();

        let request_bytes = echo_wasm_abi::encode_cbor(&request).unwrap();
        let response_bytes = observe_cbor(&request_bytes);
        match echo_wasm_abi::decode_cbor::<OkEnvelope<ObservationArtifact>>(&response_bytes) {
            Ok(envelope) => Ok(envelope.data),
            Err(_) => Err(echo_wasm_abi::decode_cbor::<ErrEnvelope>(&response_bytes).unwrap()),
        }
    }

    fn json_string_value<'a>(json: &'a str, key: &str) -> &'a str {
        let needle = format!("\"{key}\":\"");
        let start = json
            .find(&needle)
            .unwrap_or_else(|| panic!("missing JSON string field `{key}`"))
            + needle.len();
        let rest = &json[start..];
        let end = rest
            .find('"')
            .unwrap_or_else(|| panic!("unterminated JSON string field `{key}`"));
        &rest[..end]
    }

    fn assert_nonzero_hex64(field: &str, value: &str) {
        assert_eq!(value.len(), 64, "{field} should be 64 hex chars");
        assert!(
            value
                .bytes()
                .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte)),
            "{field} should be lowercase hex: {value}"
        );
        assert!(
            value.bytes().any(|byte| byte != b'0'),
            "{field} should not be all zeros"
        );
    }
}

// ---------------------------------------------------------------------------
// Console panic hook
// ---------------------------------------------------------------------------

#[cfg(feature = "console-panic")]
#[wasm_bindgen(start)]
/// Initialize console panic hook for better error messages in browser.
pub fn init_console_panic_hook() {
    console_error_panic_hook::set_once();
}

// ---------------------------------------------------------------------------
// ABI exports (current)
// ---------------------------------------------------------------------------

/// Initialize the default engine kernel.
///
/// When compiled with the `engine` feature, this creates a `WarpKernel`
/// backed by `warp-core::Engine`. Without the feature, this returns
/// a "not supported" error.
#[wasm_bindgen]
pub fn init() -> Uint8Array {
    #[cfg(feature = "engine")]
    {
        init_with_factory(warp_kernel::WarpKernel::new)
    }
    #[cfg(not(feature = "engine"))]
    {
        encode_err_raw(
            kernel_port::error_codes::NOT_SUPPORTED,
            "no engine feature enabled; install a kernel via install_kernel()",
        )
    }
}

/// Enqueue a canonical intent payload.
///
/// Returns CBOR-encoded [`DispatchResponse`](kernel_port::DispatchResponse)
/// on success, or an error envelope.
#[wasm_bindgen]
pub fn dispatch_intent(intent_bytes: &[u8]) -> Uint8Array {
    encode_result(with_kernel(|k| {
        dispatch_application_intent(k, intent_bytes)
    }))
}

/// Execute a privileged scheduler/runtime control intent.
///
/// This export is for trusted host/runtime-owner adapters. Application-facing
/// clients must not call it: application ingress uses `dispatch_intent` or
/// `dispatch_optic_intent`, product reads use `observe_optic`, and
/// `scheduler_status` remains read-only metadata. The input bytes must be a
/// packed `ControlIntentV1` EINT envelope.
#[wasm_bindgen]
pub fn dispatch_control_intent_trusted(control_intent_bytes: &[u8]) -> Uint8Array {
    let control = match unpack_control_intent_v1(control_intent_bytes) {
        Ok(control) => control,
        Err(err) => {
            return encode_err(&AbiError {
                code: kernel_port::error_codes::INVALID_PAYLOAD,
                message: format!("invalid trusted control intent payload: {err}"),
            })
        }
    };
    encode_result(with_trusted_kernel(|k| {
        k.dispatch_control_intent_trusted(control)
    }))
}

/// Propose an intent through an explicit optic dispatch request.
///
/// The request bytes must decode as canonical-CBOR `DispatchOpticIntentRequest`.
#[wasm_bindgen]
pub fn dispatch_optic_intent(request_bytes: &[u8]) -> Uint8Array {
    encode_result(dispatch_optic_intent_result(request_bytes))
}

/// Observe through an explicit optic request.
///
/// The request bytes must decode as canonical-CBOR `ObserveOpticRequest`.
#[wasm_bindgen]
pub fn observe_optic(request_bytes: &[u8]) -> Uint8Array {
    let request = match echo_wasm_abi::decode_cbor::<ObserveOpticRequest>(request_bytes) {
        Ok(request) => request,
        Err(err) => {
            return encode_err(&AbiError {
                code: kernel_port::error_codes::INVALID_PAYLOAD,
                message: format!("invalid optic observe request payload: {err}"),
            })
        }
    };
    encode_result(with_kernel_ref(|k| k.observe_optic(request)))
}

/// Observe a worldline at an explicit coordinate, frame, and projection.
///
/// The request bytes must decode as canonical-CBOR `ObservationRequest`.
#[wasm_bindgen]
pub fn observe(request_bytes: &[u8]) -> Uint8Array {
    let request = match echo_wasm_abi::decode_cbor::<ObservationRequest>(request_bytes) {
        Ok(request) => request,
        Err(err) => {
            return encode_err(&AbiError {
                code: kernel_port::error_codes::INVALID_PAYLOAD,
                message: format!("invalid observation request payload: {err}"),
            })
        }
    };
    encode_result(with_kernel_ref(|k| k.observe(request)))
}

/// Publish the local neighborhood site for an explicit observation request.
///
/// The request bytes must decode as canonical-CBOR `ObservationRequest`.
#[wasm_bindgen]
pub fn observe_neighborhood_site(request_bytes: &[u8]) -> Uint8Array {
    let request = match echo_wasm_abi::decode_cbor::<ObservationRequest>(request_bytes) {
        Ok(request) => request,
        Err(err) => {
            return encode_err(&AbiError {
                code: kernel_port::error_codes::INVALID_PAYLOAD,
                message: format!("invalid observation request payload: {err}"),
            })
        }
    };
    encode_result(with_kernel_ref(|k| k.observe_neighborhood_site(request)))
}

/// Publish the shared neighborhood-core projection for an explicit observation request.
///
/// The request bytes must decode as canonical-CBOR `ObservationRequest`.
#[wasm_bindgen]
pub fn observe_neighborhood_core(request_bytes: &[u8]) -> Uint8Array {
    let request = match echo_wasm_abi::decode_cbor::<ObservationRequest>(request_bytes) {
        Ok(request) => request,
        Err(err) => {
            return encode_err(&AbiError {
                code: kernel_port::error_codes::INVALID_PAYLOAD,
                message: format!("invalid observation request payload: {err}"),
            })
        }
    };
    encode_result(with_kernel_ref(|k| k.observe_neighborhood_core(request)))
}

/// Compare a strand suffix against its recorded base coordinate.
///
/// The request bytes must decode as canonical-CBOR `SettlementRequest`.
#[wasm_bindgen]
pub fn compare_settlement(request_bytes: &[u8]) -> Uint8Array {
    let request = match echo_wasm_abi::decode_cbor::<SettlementRequest>(request_bytes) {
        Ok(request) => request,
        Err(err) => {
            return encode_err(&AbiError {
                code: kernel_port::error_codes::INVALID_PAYLOAD,
                message: format!("invalid settlement request payload: {err}"),
            })
        }
    };
    encode_result(with_kernel_ref(|k| k.compare_settlement(request)))
}

/// Produce a deterministic settlement plan for one strand.
///
/// The request bytes must decode as canonical-CBOR `SettlementRequest`.
#[wasm_bindgen]
pub fn plan_settlement(request_bytes: &[u8]) -> Uint8Array {
    let request = match echo_wasm_abi::decode_cbor::<SettlementRequest>(request_bytes) {
        Ok(request) => request,
        Err(err) => {
            return encode_err(&AbiError {
                code: kernel_port::error_codes::INVALID_PAYLOAD,
                message: format!("invalid settlement request payload: {err}"),
            })
        }
    };
    encode_result(with_kernel_ref(|k| k.plan_settlement(request)))
}

/// Execute the deterministic settlement plan for one strand.
///
/// The request bytes must decode as canonical-CBOR `SettlementRequest`.
#[wasm_bindgen]
pub fn settle_strand(request_bytes: &[u8]) -> Uint8Array {
    let request = match echo_wasm_abi::decode_cbor::<SettlementRequest>(request_bytes) {
        Ok(request) => request,
        Err(err) => {
            return encode_err(&AbiError {
                code: kernel_port::error_codes::INVALID_PAYLOAD,
                message: format!("invalid settlement request payload: {err}"),
            })
        }
    };
    encode_result(with_kernel(|k| k.settle_strand(request)))
}

/// Return registry metadata (schema hash, codec id, registry version).
///
/// Returns CBOR-encoded [`RegistryInfo`](kernel_port::RegistryInfo).
#[wasm_bindgen]
pub fn get_registry_info() -> Uint8Array {
    encode_result(with_kernel_ref(|k| Ok(k.registry_info())))
}

/// Return the current read-only scheduler status envelope.
///
/// The returned bytes are canonical-CBOR encoded
/// [`SchedulerStatus`](kernel_port::SchedulerStatus) metadata. Callers should
/// decode the returned `Uint8Array` as `SchedulerStatus` and treat it as an
/// observation-only snapshot of scheduler lifecycle state; it does not advance
/// the runtime or mutate scheduler policy.
///
/// Returns a `NOT_INITIALIZED` ABI error envelope until a kernel has been
/// installed via [`init`].
#[wasm_bindgen]
pub fn scheduler_status() -> Uint8Array {
    encode_result(with_kernel_ref(|k| k.scheduler_status()))
}

/// Get the codec identifier from the installed registry.
#[wasm_bindgen]
pub fn get_codec_id() -> JsValue {
    let result = with_kernel_ref(|k| Ok(k.registry_info()));
    match result {
        Ok(info) => match info.codec_id {
            Some(id) => JsValue::from_str(&id),
            None => JsValue::NULL,
        },
        Err(_) => JsValue::NULL,
    }
}

/// Get the registry version from the installed registry.
#[wasm_bindgen]
pub fn get_registry_version() -> JsValue {
    let result = with_kernel_ref(|k| Ok(k.registry_info()));
    match result {
        Ok(info) => match info.registry_version {
            Some(v) => JsValue::from_str(&v),
            None => JsValue::NULL,
        },
        Err(_) => JsValue::NULL,
    }
}

/// Get the schema hash (hex) from the installed registry.
#[wasm_bindgen]
pub fn get_schema_sha256_hex() -> JsValue {
    let result = with_kernel_ref(|k| Ok(k.registry_info()));
    match result {
        Ok(info) => match info.schema_sha256_hex {
            Some(h) => JsValue::from_str(&h),
            None => JsValue::NULL,
        },
        Err(_) => JsValue::NULL,
    }
}

// ---------------------------------------------------------------------------
// Schema validation helpers (test-only, retained from previous impl)
// ---------------------------------------------------------------------------

#[cfg(test)]
fn validate_object_against_args(
    value: &serde_value::Value,
    args: &[echo_registry_api::ArgDef],
    enums: &[echo_registry_api::EnumDef],
) -> bool {
    let obj = match value {
        serde_value::Value::Map(map) => map,
        _ => return false,
    };

    // Unknown keys?
    for key in obj.keys() {
        let serde_value::Value::String(s) = key else {
            return false;
        };
        if !args.iter().any(|a| a.name == s.as_str()) {
            return false;
        }
    }

    // Required + type checks
    for arg in args {
        let v = obj.get(&serde_value::Value::String(arg.name.to_string()));
        let Some(v) = v else {
            if arg.required {
                return false;
            }
            continue;
        };
        // Type check
        let ok = if arg.list {
            match v {
                serde_value::Value::Seq(items) => {
                    items.iter().all(|item| scalar_type_ok(item, arg.ty, enums))
                }
                _ => false,
            }
        } else {
            scalar_type_ok(v, arg.ty, enums)
        };
        if !ok {
            return false;
        }
    }
    true
}

#[cfg(test)]
fn scalar_type_ok(v: &serde_value::Value, ty: &str, enums: &[echo_registry_api::EnumDef]) -> bool {
    match ty {
        "String" | "ID" => matches!(v, serde_value::Value::String(_)),
        "Boolean" => matches!(v, serde_value::Value::Bool(_)),
        "Int" => matches!(
            v,
            serde_value::Value::I8(_)
                | serde_value::Value::I16(_)
                | serde_value::Value::I32(_)
                | serde_value::Value::I64(_)
                | serde_value::Value::U8(_)
                | serde_value::Value::U16(_)
                | serde_value::Value::U32(_)
                | serde_value::Value::U64(_)
        ),
        "Float" => matches!(
            v,
            serde_value::Value::F32(_)
                | serde_value::Value::F64(_)
                | serde_value::Value::I8(_)
                | serde_value::Value::I16(_)
                | serde_value::Value::I32(_)
                | serde_value::Value::I64(_)
                | serde_value::Value::U8(_)
                | serde_value::Value::U16(_)
                | serde_value::Value::U32(_)
                | serde_value::Value::U64(_)
        ),
        other => {
            // enum check
            if let Some(def) = enums.iter().find(|e| e.name == other) {
                if let serde_value::Value::String(s) = v {
                    def.values.contains(&s.as_str())
                } else {
                    false
                }
            } else {
                false // unknown type -> reject to prevent schema drift
            }
        }
    }
}

#[cfg(test)]
mod schema_validation_tests {
    use super::*;
    use echo_registry_api::{ArgDef, EnumDef};
    use serde_value::Value as SV;
    use std::collections::BTreeMap;

    fn sv_map(entries: Vec<(SV, SV)>) -> SV {
        let mut map = BTreeMap::new();
        for (k, v) in entries {
            map.insert(k, v);
        }
        SV::Map(map)
    }

    fn enums_theme() -> Vec<EnumDef> {
        vec![EnumDef {
            name: "Theme",
            values: &["LIGHT", "DARK", "SYSTEM"],
        }]
    }

    #[test]
    fn reject_unknown_keys() {
        let args = vec![ArgDef {
            name: "path",
            ty: "String",
            required: true,
            list: false,
        }];
        let val_sv = sv_map(vec![
            (SV::String("path".into()), SV::String("ok".into())),
            (SV::String("extra".into()), SV::I64(1)),
        ]);
        assert!(!validate_object_against_args(
            &val_sv,
            &args,
            &enums_theme(),
        ));
    }

    #[test]
    fn reject_missing_required() {
        let args = vec![ArgDef {
            name: "path",
            ty: "String",
            required: true,
            list: false,
        }];
        let val_sv = sv_map(vec![]);
        assert!(!validate_object_against_args(
            &val_sv,
            &args,
            &enums_theme(),
        ));
    }

    #[test]
    fn reject_enum_mismatch() {
        let args = vec![ArgDef {
            name: "mode",
            ty: "Theme",
            required: true,
            list: false,
        }];
        let val_sv = sv_map(vec![(
            SV::String("mode".into()),
            SV::String("WRONG".into()),
        )]);
        assert!(!validate_object_against_args(
            &val_sv,
            &args,
            &enums_theme(),
        ));
    }

    #[test]
    fn reject_unknown_type() {
        let args = vec![ArgDef {
            name: "obj",
            ty: "AppState",
            required: true,
            list: false,
        }];
        let val_sv = sv_map(vec![(
            SV::String("obj".into()),
            sv_map(vec![(
                SV::String("routePath".into()),
                SV::String("/".into()),
            )]),
        )]);
        assert!(!validate_object_against_args(
            &val_sv,
            &args,
            &enums_theme(),
        ));
    }
}

#[cfg(all(test, feature = "engine"))]
#[allow(clippy::unwrap_used)]
mod init_tests {
    use super::*;
    use echo_wasm_abi::kernel_port::{
        AdmissionLawId, AdmissionOutcomeKind, BaseRef, BuiltinObserverPlan, ConflictArtifactDraft,
        ConflictReason, ControlIntentV1, CoordinateAt, DispatchOpticIntentRequest,
        DispatchResponse, EchoCoordinate, GlobalTick, HeadInfo, HeadObservation, IntentFamilyId,
        NeighborhoodCore, NeighborhoodParticipant, NeighborhoodParticipantRole,
        NeighborhoodPlurality, NeighborhoodSite, NeighborhoodSiteId, ObservationArtifact,
        ObservationAt, ObservationBasisPosture, ObservationFrame, ObservationPayload,
        ObservationProjection, OpticActorId, OpticCapability, OpticCapabilityId, OpticCause,
        OpticFocus, OpticId, OpticIntentPayload, OpticReadBudget, ParticipantRole,
        ProjectionVersion, ProvenanceRef, ReadingBudgetPosture, ReadingEnvelope,
        ReadingObserverBasis, ReadingObserverPlan, ReadingResidualPosture, ReadingRightsPosture,
        ReadingWitnessRef, RegistryInfo, ResolvedObservationCoordinate, RunCompletion, RunId,
        SchedulerMode, SchedulerState, SchedulerStatus, SettlementBasisReport, SettlementDecision,
        SettlementDelta, SettlementParentRevalidation, SettlementPlan, SettlementRequest,
        SettlementResult, SiteParticipant, SitePlurality, WorkState, WorldlineId, WorldlineTick,
        ABI_VERSION,
    };

    struct StubKernel;

    impl StubKernel {
        fn current_head() -> HeadInfo {
            HeadInfo {
                worldline_tick: WorldlineTick(0),
                commit_global_tick: None,
                state_root: vec![2; 32],
                commit_id: vec![3; 32],
            }
        }
    }

    impl KernelPort for StubKernel {
        fn dispatch_intent(&mut self, _intent_bytes: &[u8]) -> Result<DispatchResponse, AbiError> {
            Ok(DispatchResponse {
                accepted: true,
                intent_id: vec![0; 32],
                submission_id: Some(vec![1; 32]),
                submission_generation: Some(1),
                scheduler_status: SchedulerStatus {
                    state: SchedulerState::Inactive,
                    active_mode: Some(SchedulerMode::UntilIdle {
                        cycle_limit: Some(1),
                    }),
                    work_state: WorkState::Quiescent,
                    run_id: Some(RunId(1)),
                    latest_cycle_global_tick: Some(GlobalTick(1)),
                    latest_commit_global_tick: Some(GlobalTick(1)),
                    last_quiescent_global_tick: Some(GlobalTick(1)),
                    last_run_completion: Some(RunCompletion::Quiesced),
                },
            })
        }

        fn observe(&self, _request: ObservationRequest) -> Result<ObservationArtifact, AbiError> {
            let head = Self::current_head();
            Ok(ObservationArtifact {
                resolved: ResolvedObservationCoordinate {
                    observation_version: 2,
                    worldline_id: WorldlineId::from_bytes([9; 32]),
                    requested_at: ObservationAt::Frontier,
                    resolved_worldline_tick: head.worldline_tick,
                    commit_global_tick: head.commit_global_tick,
                    observed_after_global_tick: Some(GlobalTick(1)),
                    state_root: head.state_root.clone(),
                    commit_hash: head.commit_id.clone(),
                },
                reading: ReadingEnvelope {
                    observer_plan: ReadingObserverPlan::Builtin {
                        plan: BuiltinObserverPlan::CommitBoundaryHead,
                    },
                    observer_instance: None,
                    observer_basis: ReadingObserverBasis::CommitBoundary,
                    contract: None,
                    query_identity: None,
                    retained_evidence: Vec::new(),
                    witness_refs: vec![ReadingWitnessRef::EmptyFrontier {
                        worldline_id: WorldlineId::from_bytes([9; 32]),
                        state_root: head.state_root.clone(),
                        commit_hash: head.commit_id.clone(),
                    }],
                    parent_basis_posture: ObservationBasisPosture::Worldline,
                    budget_posture: ReadingBudgetPosture::UnboundedOneShot,
                    rights_posture: ReadingRightsPosture::KernelPublic,
                    residual_posture: ReadingResidualPosture::Complete,
                },
                frame: ObservationFrame::CommitBoundary,
                projection: ObservationProjection::Head,
                artifact_hash: vec![4; 32],
                payload: ObservationPayload::Head {
                    head: HeadObservation {
                        worldline_tick: head.worldline_tick,
                        commit_global_tick: head.commit_global_tick,
                        state_root: head.state_root,
                        commit_id: head.commit_id,
                    },
                },
            })
        }

        fn observe_neighborhood_site(
            &self,
            _request: ObservationRequest,
        ) -> Result<NeighborhoodSite, AbiError> {
            Ok(NeighborhoodSite {
                site_id: NeighborhoodSiteId::from_bytes([7; 32]),
                anchor: ResolvedObservationCoordinate {
                    observation_version: 2,
                    worldline_id: WorldlineId::from_bytes([9; 32]),
                    requested_at: ObservationAt::Frontier,
                    resolved_worldline_tick: WorldlineTick(0),
                    commit_global_tick: None,
                    observed_after_global_tick: Some(GlobalTick(1)),
                    state_root: vec![2; 32],
                    commit_hash: vec![3; 32],
                },
                plurality: SitePlurality::Singleton,
                participants: vec![SiteParticipant {
                    worldline_id: WorldlineId::from_bytes([9; 32]),
                    strand_id: None,
                    role: ParticipantRole::Primary,
                    tick: WorldlineTick(0),
                    state_hash: vec![2; 32],
                }],
            })
        }

        fn observe_neighborhood_core(
            &self,
            _request: ObservationRequest,
        ) -> Result<NeighborhoodCore, AbiError> {
            Ok(NeighborhoodCore {
                site_id: "site:stub".into(),
                anchor_lane_id: "wl:stub".into(),
                anchor_frame_index: 0,
                anchor_head_id: None,
                outcome_kind: AdmissionOutcomeKind::Derived,
                plurality: NeighborhoodPlurality::Singleton,
                participants: vec![NeighborhoodParticipant {
                    participant_id: "participant:stub:primary:0".into(),
                    lane_id: "wl:stub".into(),
                    strand_id: None,
                    role: NeighborhoodParticipantRole::Primary,
                    frame_index: 0,
                    state_hash: "02".repeat(32),
                }],
                summary: "Stub neighborhood core".into(),
            })
        }

        fn compare_settlement(
            &self,
            request: SettlementRequest,
        ) -> Result<SettlementDelta, AbiError> {
            let base_ref = BaseRef {
                source_worldline_id: WorldlineId::from_bytes([9; 32]),
                fork_tick: WorldlineTick(0),
                commit_hash: vec![3; 32],
                boundary_hash: vec![2; 32],
                provenance_ref: ProvenanceRef {
                    worldline_id: WorldlineId::from_bytes([9; 32]),
                    worldline_tick: WorldlineTick(0),
                    commit_hash: vec![3; 32],
                },
            };
            Ok(SettlementDelta {
                strand_id: request.strand_id,
                base_ref: base_ref.clone(),
                source_worldline_id: WorldlineId::from_bytes([4; 32]),
                source_suffix_start_tick: WorldlineTick(1),
                source_suffix_end_tick: WorldlineTick(1),
                source_entries: vec![ProvenanceRef {
                    worldline_id: WorldlineId::from_bytes([4; 32]),
                    worldline_tick: WorldlineTick(1),
                    commit_hash: vec![8; 32],
                }],
                basis_report: SettlementBasisReport {
                    parent_anchor: base_ref,
                    child_worldline_id: WorldlineId::from_bytes([4; 32]),
                    source_suffix_start_tick: WorldlineTick(1),
                    source_suffix_end_tick: Some(WorldlineTick(1)),
                    realized_parent_ref: ProvenanceRef {
                        worldline_id: WorldlineId::from_bytes([9; 32]),
                        worldline_tick: WorldlineTick(0),
                        commit_hash: vec![3; 32],
                    },
                    owned_closed_slot_count: 2,
                    parent_written_slot_count: 0,
                    parent_revalidation: SettlementParentRevalidation::AtAnchor,
                },
            })
        }

        fn plan_settlement(&self, request: SettlementRequest) -> Result<SettlementPlan, AbiError> {
            let target_base_ref = ProvenanceRef {
                worldline_id: WorldlineId::from_bytes([9; 32]),
                worldline_tick: WorldlineTick(0),
                commit_hash: vec![3; 32],
            };
            Ok(SettlementPlan {
                strand_id: request.strand_id,
                target_worldline: WorldlineId::from_bytes([9; 32]),
                target_base_ref: target_base_ref.clone(),
                basis_report: SettlementBasisReport {
                    parent_anchor: BaseRef {
                        source_worldline_id: WorldlineId::from_bytes([9; 32]),
                        fork_tick: WorldlineTick(0),
                        commit_hash: vec![3; 32],
                        boundary_hash: vec![2; 32],
                        provenance_ref: target_base_ref.clone(),
                    },
                    child_worldline_id: WorldlineId::from_bytes([4; 32]),
                    source_suffix_start_tick: WorldlineTick(1),
                    source_suffix_end_tick: Some(WorldlineTick(1)),
                    realized_parent_ref: target_base_ref,
                    owned_closed_slot_count: 2,
                    parent_written_slot_count: 0,
                    parent_revalidation: SettlementParentRevalidation::AtAnchor,
                },
                decisions: vec![SettlementDecision::ConflictArtifact {
                    artifact: ConflictArtifactDraft {
                        artifact_id: vec![7; 32],
                        source_ref: ProvenanceRef {
                            worldline_id: WorldlineId::from_bytes([4; 32]),
                            worldline_tick: WorldlineTick(1),
                            commit_hash: vec![8; 32],
                        },
                        channel_ids: vec![vec![6; 32]],
                        reason: ConflictReason::BaseDivergence,
                        overlap_revalidation: None,
                    },
                }],
            })
        }

        fn settle_strand(
            &mut self,
            request: SettlementRequest,
        ) -> Result<SettlementResult, AbiError> {
            let plan = self.plan_settlement(request)?;
            Ok(SettlementResult {
                plan,
                appended_imports: Vec::new(),
                appended_conflicts: vec![ProvenanceRef {
                    worldline_id: WorldlineId::from_bytes([9; 32]),
                    worldline_tick: WorldlineTick(1),
                    commit_hash: vec![5; 32],
                }],
                appended_plurals: Vec::new(),
                braid_shell_digest: None,
            })
        }

        fn registry_info(&self) -> RegistryInfo {
            RegistryInfo {
                codec_id: Some("stub".into()),
                registry_version: None,
                schema_sha256_hex: None,
                abi_version: ABI_VERSION,
            }
        }

        fn scheduler_status(&self) -> Result<SchedulerStatus, AbiError> {
            Ok(SchedulerStatus {
                state: SchedulerState::Inactive,
                active_mode: None,
                work_state: WorkState::Quiescent,
                run_id: None,
                latest_cycle_global_tick: None,
                latest_commit_global_tick: None,
                last_quiescent_global_tick: None,
                last_run_completion: None,
            })
        }
    }

    impl TrustedKernelControlPort for StubKernel {
        fn dispatch_control_intent_trusted(
            &mut self,
            intent: ControlIntentV1,
        ) -> Result<DispatchResponse, AbiError> {
            assert!(matches!(
                intent,
                ControlIntentV1::Start {
                    mode: SchedulerMode::UntilIdle {
                        cycle_limit: Some(1)
                    }
                }
            ));
            Ok(DispatchResponse {
                accepted: true,
                intent_id: vec![42; 32],
                submission_id: None,
                submission_generation: None,
                scheduler_status: SchedulerStatus {
                    state: SchedulerState::Inactive,
                    active_mode: None,
                    work_state: WorkState::Quiescent,
                    run_id: Some(RunId(7)),
                    latest_cycle_global_tick: Some(GlobalTick(1)),
                    latest_commit_global_tick: Some(GlobalTick(1)),
                    last_quiescent_global_tick: Some(GlobalTick(1)),
                    last_run_completion: Some(RunCompletion::Quiesced),
                },
            })
        }
    }

    #[test]
    fn clear_kernel_removes_previously_installed_kernel() {
        clear_kernel();
        install_kernel(Box::new(StubKernel));
        assert!(with_kernel_ref(|k| Ok(k.registry_info())).is_ok());

        clear_kernel();
        let result = with_kernel_ref(|k| Ok(k.registry_info()));
        assert!(result.is_err());
        let Err(err) = result else {
            unreachable!("registry_info should fail after clear_kernel");
        };
        assert_eq!(err.code, kernel_port::error_codes::NOT_INITIALIZED);
    }

    #[test]
    fn public_dispatch_rejects_packed_control_intent_start() {
        clear_kernel();
        install_kernel(Box::new(StubKernel));
        let control = echo_wasm_abi::pack_control_intent_v1(&ControlIntentV1::Start {
            mode: SchedulerMode::UntilIdle {
                cycle_limit: Some(1),
            },
        })
        .unwrap();

        let response = dispatch_intent_cbor(&control);
        let err: ErrEnvelope = echo_wasm_abi::decode_cbor(&response).unwrap();

        assert_eq!(err.code, kernel_port::error_codes::FORBIDDEN_CONTROL_INTENT);
    }

    #[test]
    fn trusted_control_dispatches_packed_control_intent_start() {
        clear_kernel();
        install_trusted_kernel(Box::new(StubKernel));
        let control = echo_wasm_abi::pack_control_intent_v1(&ControlIntentV1::Start {
            mode: SchedulerMode::UntilIdle {
                cycle_limit: Some(1),
            },
        })
        .unwrap();

        let response = dispatch_control_intent_trusted_cbor(&control);
        let envelope: OkEnvelope<DispatchResponse> = echo_wasm_abi::decode_cbor(&response).unwrap();

        assert!(envelope.data.accepted);
        assert_eq!(envelope.data.intent_id, vec![42; 32]);
        assert_eq!(
            envelope.data.scheduler_status.last_run_completion,
            Some(RunCompletion::Quiesced)
        );
    }

    #[test]
    fn trusted_control_is_unavailable_for_app_only_installed_kernel() {
        clear_kernel();
        install_kernel(Box::new(StubKernel));
        let control = echo_wasm_abi::pack_control_intent_v1(&ControlIntentV1::Start {
            mode: SchedulerMode::UntilIdle {
                cycle_limit: Some(1),
            },
        })
        .unwrap();

        let response = dispatch_control_intent_trusted_cbor(&control);
        let err: ErrEnvelope = echo_wasm_abi::decode_cbor(&response).unwrap();

        assert_eq!(err.code, kernel_port::error_codes::NOT_SUPPORTED);
    }

    #[test]
    fn trusted_control_rejects_non_control_intent_envelope() {
        clear_kernel();
        install_trusted_kernel(Box::new(StubKernel));
        let app_intent = echo_wasm_abi::pack_intent_v1(1, b"not-control").unwrap();

        let response = dispatch_control_intent_trusted_cbor(&app_intent);
        let err: ErrEnvelope = echo_wasm_abi::decode_cbor(&response).unwrap();

        assert_eq!(err.code, kernel_port::error_codes::INVALID_PAYLOAD);
    }

    #[test]
    fn public_dispatch_rejects_hand_built_reserved_control_op_id() {
        clear_kernel();
        install_kernel(Box::new(StubKernel));
        let mut bytes = Vec::new();
        bytes.extend_from_slice(b"EINT");
        bytes.extend_from_slice(&CONTROL_INTENT_V1_OP_ID.to_le_bytes());
        bytes.extend_from_slice(&0u32.to_le_bytes());

        let response = dispatch_intent_cbor(&bytes);
        let err: ErrEnvelope = echo_wasm_abi::decode_cbor(&response).unwrap();

        assert_eq!(err.code, kernel_port::error_codes::FORBIDDEN_CONTROL_INTENT);
    }

    #[test]
    fn public_optic_dispatch_rejects_hand_built_reserved_control_op_id() {
        clear_kernel();
        install_kernel(Box::new(StubKernel));

        let worldline_id = WorldlineId::from_bytes([3; 32]);
        let focus = OpticFocus::Worldline { worldline_id };
        let actor = OpticActorId::from_bytes([4; 32]);
        let intent_family = IntentFamilyId::from_bytes([5; 32]);
        let mut bytes = Vec::new();
        bytes.extend_from_slice(b"EINT");
        bytes.extend_from_slice(&CONTROL_INTENT_V1_OP_ID.to_le_bytes());
        bytes.extend_from_slice(&0u32.to_le_bytes());

        let request = DispatchOpticIntentRequest {
            optic_id: OpticId::from_bytes([1; 32]),
            base_coordinate: EchoCoordinate::Worldline {
                worldline_id,
                at: CoordinateAt::Frontier,
            },
            intent_family,
            focus: focus.clone(),
            cause: OpticCause {
                actor,
                cause_hash: vec![6; 32],
                label: Some("optic dispatch".into()),
            },
            capability: OpticCapability {
                capability_id: OpticCapabilityId::from_bytes([7; 32]),
                actor,
                issuer_ref: None,
                policy_hash: vec![8; 32],
                allowed_focus: focus,
                projection_version: ProjectionVersion(1),
                reducer_version: None,
                allowed_intent_family: intent_family,
                max_budget: OpticReadBudget {
                    max_bytes: Some(4096),
                    max_nodes: Some(64),
                    max_ticks: Some(8),
                    max_attachments: Some(0),
                },
            },
            admission_law: AdmissionLawId::from_bytes([9; 32]),
            payload: OpticIntentPayload::EintV1 { bytes },
        };
        let request_bytes = echo_wasm_abi::encode_cbor(&request).unwrap();

        let err = dispatch_optic_intent_result(&request_bytes).unwrap_err();

        assert_eq!(err.code, kernel_port::error_codes::FORBIDDEN_CONTROL_INTENT);
    }

    #[test]
    fn init_failure_clears_preexisting_kernel() {
        clear_kernel();
        install_kernel(Box::new(StubKernel));
        let result = build_kernel_head(|| Err(warp_kernel::KernelInitError::NonFreshEngine));
        assert!(result.is_err());
        let Err(err) = result else {
            unreachable!("build_kernel_head unexpectedly succeeded");
        };
        assert_eq!(err.code, kernel_port::error_codes::ENGINE_ERROR);

        let result = with_kernel_ref(|k| Ok(k.registry_info()));
        assert!(result.is_err());
        let Err(err) = result else {
            unreachable!("registry_info should fail after init failure");
        };
        assert_eq!(err.code, kernel_port::error_codes::NOT_INITIALIZED);
    }

    #[test]
    fn neighborhood_observation_uses_installed_kernel() {
        clear_kernel();
        install_kernel(Box::new(StubKernel));
        let request = ObservationRequest::builtin_one_shot(
            kernel_port::ObservationCoordinate {
                worldline_id: WorldlineId::from_bytes([9; 32]),
                at: ObservationAt::Frontier,
            },
            ObservationFrame::CommitBoundary,
            ObservationProjection::Head,
        )
        .unwrap();
        let site = with_kernel_ref(|k| k.observe_neighborhood_site(request)).unwrap();
        assert_eq!(site.plurality, SitePlurality::Singleton);
        assert_eq!(site.participants.len(), 1);
        assert_eq!(site.participants[0].role, ParticipantRole::Primary);
    }

    #[test]
    fn neighborhood_core_publication_uses_installed_kernel() {
        clear_kernel();
        install_kernel(Box::new(StubKernel));
        let request = ObservationRequest::builtin_one_shot(
            kernel_port::ObservationCoordinate {
                worldline_id: WorldlineId::from_bytes([9; 32]),
                at: ObservationAt::Frontier,
            },
            ObservationFrame::CommitBoundary,
            ObservationProjection::Head,
        )
        .unwrap();
        let core = with_kernel_ref(|k| k.observe_neighborhood_core(request)).unwrap();
        assert_eq!(core.outcome_kind, AdmissionOutcomeKind::Derived);
        assert_eq!(core.plurality, NeighborhoodPlurality::Singleton);
        assert_eq!(core.participants.len(), 1);
        assert_eq!(
            core.participants[0].role,
            NeighborhoodParticipantRole::Primary
        );
    }

    #[test]
    fn settlement_publication_uses_installed_kernel() {
        clear_kernel();
        install_kernel(Box::new(StubKernel));
        let request = SettlementRequest {
            strand_id: kernel_port::StrandId::from_bytes([4; 32]),
        };

        let delta = with_kernel_ref(|k| k.compare_settlement(request.clone())).unwrap();
        assert_eq!(delta.strand_id, request.strand_id);
        assert_eq!(delta.source_entries.len(), 1);

        let plan = with_kernel_ref(|k| k.plan_settlement(request.clone())).unwrap();
        assert_eq!(plan.decisions.len(), 1);
        assert!(matches!(
            &plan.decisions[0],
            SettlementDecision::ConflictArtifact { artifact }
                if artifact.reason == ConflictReason::BaseDivergence
        ));

        let result = with_kernel(|k| k.settle_strand(request)).unwrap();
        assert!(result.appended_imports.is_empty());
        assert_eq!(result.appended_conflicts.len(), 1);
    }
}
