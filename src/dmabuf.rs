//! Lists the DMA-BUF modifiers the GPU supports, so the compositor can hand us
//! GPU buffers. The pixels are never imported or read.

use std::ffi::c_void;

use khronos_egl as egl;

type QueryModifiers =
    unsafe extern "system" fn(*mut c_void, i32, i32, *mut u64, *mut u32, *mut i32) -> u32;

/// `DRM_FORMAT_MOD_INVALID`: an implicit, driver-chosen layout.
const MOD_INVALID: u64 = 0x00ff_ffff_ffff_ffff;

/// Modifiers for a DRM fourcc. Always contains at least the implicit one.
pub fn modifiers(fourcc: u32) -> Vec<u64> {
    let mut list = query(fourcc).unwrap_or_default();
    list.push(MOD_INVALID);
    list
}

fn query(fourcc: u32) -> Option<Vec<u64>> {
    // SAFETY: loads the system libEGL.
    let lib = unsafe { egl::DynamicInstance::<egl::EGL1_4>::load_required() }.ok()?;
    // SAFETY: the default display is always a valid argument.
    let display = unsafe { lib.get_display(egl::DEFAULT_DISPLAY) }?;
    lib.initialize(display).ok()?;
    let proc = lib.get_proc_address("eglQueryDmaBufModifiersEXT")?;
    // SAFETY: the signature matches EGL_EXT_image_dma_buf_import_modifiers.
    let query: QueryModifiers = unsafe { std::mem::transmute(proc) };
    let dpy = display.as_ptr();
    let format = fourcc as i32;
    let mut count = 0;
    // SAFETY: a zero-sized query only writes `count`.
    let ok = unsafe {
        query(
            dpy,
            format,
            0,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            &mut count,
        )
    };
    if ok == 0 || count <= 0 {
        return None;
    }
    let mut mods = vec![0u64; count as usize];
    // SAFETY: `mods` holds `count` entries.
    let ok = unsafe {
        query(
            dpy,
            format,
            count,
            mods.as_mut_ptr(),
            std::ptr::null_mut(),
            &mut count,
        )
    };
    (ok != 0).then(|| {
        mods.truncate(count as usize);
        mods
    })
}
