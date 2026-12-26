use std::panic::{AssertUnwindSafe, catch_unwind};
use std::slice;

#[forbid(unsafe_code)]
pub mod protocol;

pub const LOOM_PHYSICS_OK: i32 = 0;
pub const LOOM_PHYSICS_ERR_INVALID_ARGS: i32 = -1;
pub const LOOM_PHYSICS_ERR_INVALID_HANDLE: i32 = -2;
pub const LOOM_PHYSICS_ERR_BUFFER_TOO_SMALL: i32 = -3;
pub const LOOM_PHYSICS_ERR_PROTOCOL: i32 = -4;
pub const LOOM_PHYSICS_ERR_PANIC: i32 = -5;

const MAX_INPUT_LEN: usize = 64 * 1024 * 1024;

fn guard<T>(fallback: T, f: impl FnOnce() -> T) -> T {
    catch_unwind(AssertUnwindSafe(f)).unwrap_or(fallback)
}

fn valid_in(ptr: *const u8, len: usize) -> bool {
    len <= MAX_INPUT_LEN && (len == 0 || !ptr.is_null())
}

fn valid_out(ptr: *mut u8, cap: usize, out_len: *mut usize) -> bool {
    !out_len.is_null() && cap <= isize::MAX as usize && (cap == 0 || !ptr.is_null())
}

unsafe fn in_slice<'a>(ptr: *const u8, len: usize) -> &'a [u8] {
    if len == 0 { &[] } else { unsafe { slice::from_raw_parts(ptr, len) } }
}

unsafe fn write_out(data: &[u8], out_ptr: *mut u8, out_cap: usize, out_len: *mut usize) -> i32 {
    unsafe { *out_len = data.len() };
    if data.len() > out_cap {
        return LOOM_PHYSICS_ERR_BUFFER_TOO_SMALL;
    }
    if !data.is_empty() {
        unsafe { slice::from_raw_parts_mut(out_ptr, data.len()) }.copy_from_slice(data);
    }
    LOOM_PHYSICS_OK
}

#[unsafe(no_mangle)]
pub extern "C" fn loom_physics_world_create(def_ptr: *const u8, def_len: usize) -> u64 {
    guard(0, || {
        if !valid_in(def_ptr, def_len) {
            return 0;
        }
        protocol::world_create(unsafe { in_slice(def_ptr, def_len) }).unwrap_or(0)
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn loom_physics_world_destroy(handle: u64) -> i32 {
    guard(LOOM_PHYSICS_ERR_PANIC, || protocol::world_destroy(handle))
}

#[unsafe(no_mangle)]
pub extern "C" fn loom_physics_world_exec(
    handle: u64, in_ptr: *const u8, in_len: usize, out_ptr: *mut u8, out_cap: usize, out_len: *mut usize,
) -> i32 {
    guard(LOOM_PHYSICS_ERR_PANIC, || {
        if !valid_in(in_ptr, in_len) || !valid_out(out_ptr, out_cap, out_len) {
            return LOOM_PHYSICS_ERR_INVALID_ARGS;
        }
        let decoded = protocol::decode_world_batch(unsafe { in_slice(in_ptr, in_len) });
        protocol::world_exec_decoded(handle, decoded, |d| unsafe { write_out(d, out_ptr, out_cap, out_len) })
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn loom_physics_world_read_out(
    handle: u64, out_ptr: *mut u8, out_cap: usize, out_len: *mut usize,
) -> i32 {
    guard(LOOM_PHYSICS_ERR_PANIC, || {
        if !valid_out(out_ptr, out_cap, out_len) {
            return LOOM_PHYSICS_ERR_INVALID_ARGS;
        }
        protocol::world_read_out(handle, |d| unsafe { write_out(d, out_ptr, out_cap, out_len) })
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn loom_physics_deformable_create(
    in_ptr: *const u8, in_len: usize, out_ptr: *mut u8, out_cap: usize, out_len: *mut usize,
) -> u64 {
    guard(0, || {
        if !valid_in(in_ptr, in_len) || !valid_out(out_ptr, out_cap, out_len) {
            return 0;
        }
        let Ok(spec) = protocol::decode_deformable_spec(unsafe { in_slice(in_ptr, in_len) }) else {
            return 0;
        };
        protocol::deformable_create_decoded(spec, |d| unsafe {
            let _ = write_out(d, out_ptr, out_cap, out_len);
        })
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn loom_physics_deformable_destroy(handle: u64) -> i32 {
    guard(LOOM_PHYSICS_ERR_PANIC, || protocol::deformable_destroy(handle))
}

#[unsafe(no_mangle)]
pub extern "C" fn loom_physics_deformable_exec(
    handle: u64, in_ptr: *const u8, in_len: usize, out_ptr: *mut u8, out_cap: usize, out_len: *mut usize,
) -> i32 {
    guard(LOOM_PHYSICS_ERR_PANIC, || {
        if !valid_in(in_ptr, in_len) || !valid_out(out_ptr, out_cap, out_len) {
            return LOOM_PHYSICS_ERR_INVALID_ARGS;
        }
        let decoded = protocol::decode_deformable_batch(unsafe { in_slice(in_ptr, in_len) });
        protocol::deformable_exec_decoded(handle, decoded, |d| unsafe { write_out(d, out_ptr, out_cap, out_len) })
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn loom_physics_deformable_read_out(
    handle: u64, out_ptr: *mut u8, out_cap: usize, out_len: *mut usize,
) -> i32 {
    guard(LOOM_PHYSICS_ERR_PANIC, || {
        if !valid_out(out_ptr, out_cap, out_len) {
            return LOOM_PHYSICS_ERR_INVALID_ARGS;
        }
        protocol::deformable_read_out(handle, |d| unsafe { write_out(d, out_ptr, out_cap, out_len) })
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn loom_physics_stateless_exec(
    in_ptr: *const u8, in_len: usize, out_ptr: *mut u8, out_cap: usize, out_len: *mut usize,
) -> i32 {
    guard(LOOM_PHYSICS_ERR_PANIC, || {
        if !valid_in(in_ptr, in_len) || !valid_out(out_ptr, out_cap, out_len) {
            return LOOM_PHYSICS_ERR_INVALID_ARGS;
        }
        match protocol::stateless_exec(unsafe { in_slice(in_ptr, in_len) }) {
            Ok(data) => unsafe { write_out(&data, out_ptr, out_cap, out_len) },
            Err(code) => code,
        }
    })
}
