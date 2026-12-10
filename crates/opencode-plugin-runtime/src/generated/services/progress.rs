//! Typed host bindings for the `Progress` service.
//! Generated from crates/opencode-plugin-spec/contract.json by `cargo run -p opencode-plugin-spec -- --write`. Do not edit.

#![forbid(unsafe_code)]
#![allow(dead_code, unused_imports)]

use std::collections::BTreeMap;
use std::rc::Rc;

use opencode_plugin_spec as spec;
use rune_psychoscript::bridge::{HostCtx, Key, Val};
use rune_psychoscript::{Data, JsResult};

use crate::bindings::{
    EncodeVal, Encoded, HostHandle, RecordWithRaw, TypedCompleter, arg_enum, arg_opt_enum,
    arg_opt_record, arg_opt_record_with_raw, arg_opt_val, arg_record_with_raw,
    check_method_half, check_service_half,
};
use crate::generated::records;
use crate::js::{
    arg_bool, arg_bytes, arg_decode, arg_f64, arg_i64, arg_opt_bool, arg_opt_bytes,
    arg_opt_f64, arg_opt_i64, arg_opt_str, arg_opt_u64, arg_str, arg_str_vec, arg_u64,
    arg_val, async_method, method,
};

pub const SERVICE: &str = "Progress";
pub const HALVES: &[spec::Half] = &[spec::Half::Window];
pub const SIGNALS: &[&str] = &[];
pub const KEY_REPORT: Key = Key::new("Report");
pub const KEY_CLEAR: Key = Key::new("Clear");

/// Typed host implementation trait for `Progress`.
pub trait Service: 'static {
    /// Fold one progress event into its run card at the chat, timeline-end, or window-bottom mount.
    fn report(&self, ctx: &mut HostCtx<'_>, event: spec::ProgressEvent) -> JsResult<()>;
    /// Remove one run's card. Returns false when no such run is showing or was reported by this half.
    fn clear(&self, ctx: &mut HostCtx<'_>, run: String) -> JsResult<bool>;
}

/// Registers all `Progress` methods on `obj` using static keys after checking `half`.
pub fn register<S: Service>(ctx: &mut HostCtx<'_>, obj: Val, half: spec::Half, svc: Rc<S>) -> JsResult<()> {
    check_service_half(SERVICE, HALVES, half)?;
    let svc_0 = Rc::clone(&svc);
    method(ctx, obj, KEY_REPORT.as_str(), move |ctx, args| {
        let p0 = arg_decode::<spec::ProgressEvent>(ctx, args, 0, "ProgressEvent")?;
        Ok(svc_0.report(ctx, p0)?.encode_val(ctx))
    });
    method(ctx, obj, KEY_CLEAR.as_str(), move |ctx, args| {
        let p0 = arg_str(ctx, args, 0)?;
        Ok(svc.clear(ctx, p0)?.encode_val(ctx))
    });
    Ok(())
}
