use std::collections::HashMap;

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(crate) enum Pressure {
    #[default]
    Normal,
    Warning,
    Critical,
}

#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct System {
    pub(crate) total: u64,
    pub(crate) used: u64,
    pub(crate) app: u64,
    pub(crate) wired: u64,
    pub(crate) compressed: u64,
    pub(crate) swap_used: u64,
    pub(crate) pressure: Pressure,
}

#[derive(Clone, Debug)]
pub(crate) struct Process {
    pub(crate) pid: u32,
    pub(crate) parent: u32,
    pub(crate) footprint: u64,
    pub(crate) group: String,
}

#[derive(Clone, Debug, Default)]
pub(crate) struct Processes {
    pub(crate) list: Vec<Process>,
    pub(crate) unreadable: usize,
}

pub(crate) fn tree(processes: &[Process], root: u32) -> Vec<usize> {
    let mut children: HashMap<u32, Vec<usize>> = HashMap::new();
    for (index, process) in processes.iter().enumerate() {
        if process.pid != process.parent {
            children.entry(process.parent).or_default().push(index);
        }
    }
    let mut members: Vec<usize> = processes
        .iter()
        .position(|process| process.pid == root)
        .into_iter()
        .collect();
    let mut next = 0;
    while let Some(&index) = members.get(next) {
        members.extend(children.get(&processes[index].pid).into_iter().flatten());
        next += 1;
    }
    members
}

#[cfg(target_os = "macos")]
pub(crate) use macos::{processes, system};

#[cfg(not(target_os = "macos"))]
pub(crate) fn system() -> Option<System> {
    None
}

#[cfg(not(target_os = "macos"))]
pub(crate) fn processes() -> Processes {
    Processes::default()
}

#[cfg(target_os = "macos")]
#[allow(
    unsafe_code,
    reason = "Darwin exposes memory statistics only through C calls"
)]
mod macos {
    use libproc::bsd_info::BSDInfo;
    use libproc::pid_rusage::{RUsageInfoV2, pidrusage};
    use libproc::proc_pid;
    use libproc::processes::{ProcFilter, pids_by_type};

    use super::{Pressure, Process, Processes, System};

    fn sysctl<T: Copy>(name: &std::ffi::CStr) -> Option<T> {
        let mut value = unsafe { std::mem::zeroed::<T>() };
        let mut length = size_of::<T>();
        let status = unsafe {
            libc::sysctlbyname(
                name.as_ptr(),
                (&raw mut value).cast(),
                &raw mut length,
                std::ptr::null_mut(),
                0,
            )
        };
        (status == 0 && length == size_of::<T>()).then_some(value)
    }

    #[allow(
        deprecated,
        reason = "mach_host_self is only deprecated in favour of the mach2 crate"
    )]
    pub(crate) fn system() -> Option<System> {
        let total = sysctl::<u64>(c"hw.memsize")?;
        let page = u64::try_from(unsafe { libc::sysconf(libc::_SC_PAGESIZE) }).ok()?;
        let mut vm = unsafe { std::mem::zeroed::<libc::vm_statistics64>() };
        let mut count = libc::HOST_VM_INFO64_COUNT;
        let status = unsafe {
            libc::host_statistics64(
                libc::mach_host_self(),
                libc::HOST_VM_INFO64,
                (&raw mut vm).cast(),
                &raw mut count,
            )
        };
        if status != libc::KERN_SUCCESS {
            return None;
        }
        let pages = |count: u32| u64::from(count) * page;
        let app = pages(vm.internal_page_count).saturating_sub(pages(vm.purgeable_count));
        let wired = pages(vm.wire_count);
        let compressed = pages(vm.compressor_page_count);
        let swap = sysctl::<libc::xsw_usage>(c"vm.swapusage");
        let pressure = match sysctl::<i32>(c"kern.memorystatus_vm_pressure_level") {
            Some(4) => Pressure::Critical,
            Some(2) => Pressure::Warning,
            _ => Pressure::Normal,
        };
        Some(System {
            total,
            used: app + wired + compressed,
            app,
            wired,
            compressed,
            swap_used: swap.map_or(0, |swap| swap.xsu_used),
            pressure,
        })
    }

    pub(crate) fn processes() -> Processes {
        let mut processes = Processes::default();
        for pid in pids_by_type(ProcFilter::All).unwrap_or_default() {
            let Ok(id) = i32::try_from(pid) else { continue };
            if id == 0 {
                continue;
            }
            let (Ok(usage), Ok(info)) = (
                pidrusage::<RUsageInfoV2>(id),
                proc_pid::pidinfo::<BSDInfo>(id, 0),
            ) else {
                processes.unreadable += 1;
                continue;
            };
            processes.list.push(Process {
                pid,
                parent: info.pbi_ppid,
                footprint: usage.ri_phys_footprint,
                group: group(id),
            });
        }
        processes
    }

    unsafe extern "C" {
        // Private libSystem call that Activity Monitor uses to attribute helper processes to their app.
        fn responsibility_get_pid_responsible_for_pid(pid: i32) -> i32;
    }

    fn group(pid: i32) -> String {
        let responsible = unsafe { responsibility_get_pid_responsible_for_pid(pid) };
        let pid = if responsible > 0 { responsible } else { pid };
        let path = proc_pid::pidpath(pid).unwrap_or_default();
        path.split('/')
            .find_map(|part| part.strip_suffix(".app"))
            .map(str::to_owned)
            .or_else(|| proc_pid::name(pid).ok())
            .unwrap_or_else(|| pid.to_string())
    }
}
