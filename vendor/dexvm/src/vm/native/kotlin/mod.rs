//! Kotlin native bridge modules.
//!
//! This file intentionally contains module declarations and table exports only.

pub(crate) mod kbase64;
mod collections;
mod intrinsics;
pub(crate) mod io;
mod jvm;
mod lazy;
mod ranges;
mod result;
mod sequences;
mod statics;
mod support;
mod text;
mod time;
mod tuples;
mod unsigned;

pub(crate) use kbase64::TABLE as BASE64_TABLE;
pub(crate) use kbase64::{
    lazy_base64_default, lazy_base64_padding_absent, lazy_base64_padding_absent_optional,
    lazy_base64_padding_present, lazy_base64_padding_present_optional,
};
pub(crate) use collections::TABLE as COLLECTIONS_TABLE;
pub(crate) use intrinsics::TABLE as INTRINSICS_TABLE;
pub(crate) use io::TABLE as IO_TABLE;
pub(crate) use jvm::TABLE as JVM_TABLE;
pub(crate) use lazy::{
    lazy_lazy_mode_none, lazy_lazy_mode_publication, lazy_lazy_mode_synchronized,
    lazy_regex_option_comments, lazy_regex_option_dot_matches_all, lazy_regex_option_ignore_case,
    lazy_regex_option_literal, lazy_regex_option_multiline, lazy_regex_option_unix_lines,
    TABLE as LAZY_TABLE,
};
pub(crate) use ranges::TABLE as RANGES_TABLE;
pub(crate) use result::TABLE as RESULT_TABLE;
pub(crate) use sequences::TABLE as SEQUENCES_TABLE;
pub(crate) use sequences::{seq_guest_has_next, seq_guest_next, SeqIter};
pub(crate) use statics::{
    clock_system_instance as lazy_clock_system_instance,
    duration_companion as lazy_duration_companion, duration_unit_days as lazy_duration_unit_days,
    duration_unit_hours as lazy_duration_unit_hours,
    duration_unit_micros as lazy_duration_unit_micros,
    duration_unit_millis as lazy_duration_unit_millis,
    duration_unit_minutes as lazy_duration_unit_minutes,
    duration_unit_nanos as lazy_duration_unit_nanos,
    duration_unit_seconds as lazy_duration_unit_seconds, global_scope as lazy_global_scope,
    result_companion as lazy_result_companion,
    time_source_monotonic as lazy_time_source_monotonic, unit_instance as lazy_unit_instance,
};
pub(crate) use support::{compare_with, lazy_type_projection_companion, opaque_inst};
pub(crate) use support::lazy_uuid_companion;
pub(crate) use support::lazy_random_default;
pub(crate) use support::{
    lazy_double_companion_object, lazy_float_companion_object, lazy_int_companion_object,
    lazy_string_companion_object,
};
pub(crate) use support::TABLE as SUPPORT_TABLE;
pub(crate) use text::*;
pub(crate) use time::{instant_iso, lazy_instant_companion, parse_iso_instant};
pub(crate) use time::TABLE as TIME_TABLE;
pub(crate) use tuples::TABLE as TUPLES_TABLE;
pub(crate) use unsigned::TABLE as UNSIGNED_TABLE;
