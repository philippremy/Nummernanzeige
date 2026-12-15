//! How many compiler processes the build can run at once without running
//! out of memory.

/// Memory set aside per compiler process. The biggest crates of the build
/// (`windows` with its many features, `naga`, GPUI itself, the final LTO
/// step) each take up to about this much at `opt-level = "z"` with one
/// codegen unit.
const BYTES_PER_JOB: u64 = 2 * 1024 * 1024 * 1024;

/// One job per core (Cargo's default), but no more than the free memory
/// holds, and at least one.
pub fn job_limit() -> usize {
    let cores = std::thread::available_parallelism().map_or(1, |n| n.get());
    let by_memory = available_bytes().map_or(cores, |bytes| (bytes / BYTES_PER_JOB) as usize);
    by_memory.clamp(1, cores)
}

/// Free memory: the smaller of free physical memory and what may still be
/// committed (RAM plus page file). `None` if it cannot be determined.
#[cfg(windows)]
fn available_bytes() -> Option<u64> {
    // `MEMORYSTATUSEX` from the Windows API.
    #[repr(C)]
    struct MemoryStatusEx {
        length: u32,
        memory_load: u32,
        total_phys: u64,
        avail_phys: u64,
        total_page_file: u64,
        avail_page_file: u64,
        total_virtual: u64,
        avail_virtual: u64,
        avail_extended_virtual: u64,
    }

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GlobalMemoryStatusEx(buffer: *mut MemoryStatusEx) -> i32;
    }

    let mut status = MemoryStatusEx {
        length: size_of::<MemoryStatusEx>() as u32,
        memory_load: 0,
        total_phys: 0,
        avail_phys: 0,
        total_page_file: 0,
        avail_page_file: 0,
        total_virtual: 0,
        avail_virtual: 0,
        avail_extended_virtual: 0,
    };
    // SAFETY: `status` is a correctly sized `MEMORYSTATUSEX` with `dwLength` set.
    let ok = unsafe { GlobalMemoryStatusEx(&mut status) } != 0;
    ok.then(|| status.avail_phys.min(status.avail_page_file))
}

#[cfg(not(windows))]
fn available_bytes() -> Option<u64> {
    None
}
