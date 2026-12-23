//! Memory that was freed but not handed back.

/// Hands freed memory back to the system. Windows keeps some 50 MB after a dozen large invoices. glibc keeps
/// what was freed, most of all what another thread freed: a validated 10 MB invoice would stay on the app's
/// account until the next one.
pub fn give_back() {
    #[cfg(all(target_os = "linux", target_env = "gnu"))]
    {
        unsafe extern "C" {
            fn malloc_trim(pad: usize) -> i32;
        }
        // SAFETY: glibc's own function, safe to call from any thread at any time.
        unsafe {
            malloc_trim(0);
        }
    }
    #[cfg(windows)]
    {
        #[repr(C)]
        struct Optimize {
            version: u32,
            flags: u32,
        }
        unsafe extern "system" {
            fn GetProcessHeap() -> *mut std::ffi::c_void;
            fn HeapCompact(heap: *mut std::ffi::c_void, flags: u32) -> usize;
            fn HeapSetInformation(heap: *mut std::ffi::c_void, class: u32, information: *const Optimize, length: usize) -> i32;
        }
        const HEAP_OPTIMIZE_RESOURCES: u32 = 3;
        let all = Optimize { version: 1, flags: 0 };
        // SAFETY: the system's own functions, safe to call from any thread at any time. No heap named means
        // all of them.
        unsafe {
            HeapSetInformation(std::ptr::null_mut(), HEAP_OPTIMIZE_RESOURCES, &all, size_of::<Optimize>());
            HeapCompact(GetProcessHeap(), 0);
        }
    }
}

/// To be called first of all. glibc gives each thread a pool of its own, and what the window keeps of a
/// validation's pool holds the rest of it back; with one pool a large invoice leaves some 30 MB less behind.
pub fn prepare() {
    #[cfg(all(target_os = "linux", target_env = "gnu"))]
    {
        const M_ARENA_MAX: i32 = -8;
        unsafe extern "C" {
            fn mallopt(option: i32, value: i32) -> i32;
        }
        // SAFETY: glibc's own function, called before there are other threads.
        unsafe {
            mallopt(M_ARENA_MAX, 1);
        }
    }
}
