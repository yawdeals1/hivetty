//! One Windows job object per pane shell, so every process the shell starts can be found later
//! (listening ports in the sidebar), even after its parent exits. A coding agent that starts a dev
//! server with `nohup … &`, `Start-Process` or `cmd /c start` leaves the server orphaned: its
//! parent pid points at a dead process, so walking the process tree down from the shell misses
//! it. Job membership is inherited by every descendant and survives the parent's exit.
//!
//! The job only groups processes. It sets no limits except allowing explicit breakaway (so a
//! program that asks for CREATE_BREAKAWAY_FROM_JOB still starts), and closing it kills nothing.

use windows_sys::Win32::Foundation::{CloseHandle, GetLastError, ERROR_MORE_DATA, HANDLE};
use windows_sys::Win32::System::JobObjects::{
    AssignProcessToJobObject, CreateJobObjectW, JobObjectBasicProcessIdList, JobObjectExtendedLimitInformation, QueryInformationJobObject,
    SetInformationJobObject, JOBOBJECT_BASIC_PROCESS_ID_LIST, JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JOB_OBJECT_LIMIT_BREAKAWAY_OK,
};
use windows_sys::Win32::System::Threading::{OpenProcess, PROCESS_SET_QUOTA, PROCESS_TERMINATE};

pub struct PaneJob(HANDLE);

// The handle is only used with thread-safe Win32 calls.
unsafe impl Send for PaneJob {}
unsafe impl Sync for PaneJob {}

impl PaneJob {
    /// Put `pid` (and so everything it starts from now on) into a new job.
    pub fn attach(pid: u32) -> Option<PaneJob> {
        unsafe {
            let job = CreateJobObjectW(std::ptr::null(), std::ptr::null());
            if job.is_null() {
                return None;
            }
            let job = PaneJob(job);
            let mut info: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = std::mem::zeroed();
            info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_BREAKAWAY_OK;
            SetInformationJobObject(job.0, JobObjectExtendedLimitInformation, (&info as *const JOBOBJECT_EXTENDED_LIMIT_INFORMATION).cast(), std::mem::size_of_val(&info) as u32);
            let proc = OpenProcess(PROCESS_SET_QUOTA | PROCESS_TERMINATE, 0, pid);
            if proc.is_null() {
                return None;
            }
            let ok = AssignProcessToJobObject(job.0, proc);
            CloseHandle(proc);
            (ok != 0).then_some(job)
        }
    }

    /// Ids of the processes currently in the job.
    pub fn pids(&self) -> Vec<u32> {
        let mut cap = 64usize;
        for _ in 0..4 {
            // header (two u32s = one usize on 64-bit) + `cap` ids; usize-aligned
            let mut buf = vec![0usize; cap + 2];
            let bytes = (buf.len() * std::mem::size_of::<usize>()) as u32;
            let list = buf.as_mut_ptr() as *mut JOBOBJECT_BASIC_PROCESS_ID_LIST;
            let ok = unsafe { QueryInformationJobObject(self.0, JobObjectBasicProcessIdList, list.cast(), bytes, std::ptr::null_mut()) };
            let (assigned, listed) = unsafe { ((*list).NumberOfAssignedProcesses as usize, (*list).NumberOfProcessIdsInList as usize) };
            if ok == 0 && unsafe { GetLastError() } != ERROR_MORE_DATA {
                return Vec::new();
            }
            if ok != 0 || listed >= assigned {
                let ids = unsafe { std::ptr::addr_of!((*list).ProcessIdList) as *const usize };
                return (0..listed.min(cap)).map(|i| unsafe { *ids.add(i) } as u32).collect();
            }
            cap = assigned + 32;
        }
        Vec::new()
    }
}

impl Drop for PaneJob {
    fn drop(&mut self) {
        unsafe { CloseHandle(self.0) };
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::windows::process::CommandExt;

    /// A grandchild whose parent has exited is still found through the job.
    #[test]
    fn orphans_stay_in_the_job() {
        // cmd starts a long-lived ping detached from itself, then exits at once
        let mut parent = std::process::Command::new("cmd.exe")
            .raw_arg("/d /c \"ping -n 2 127.0.0.1 >nul & start /b ping -n 30 127.0.0.1 >nul\"")
            .creation_flags(0x0800_0000)
            .spawn()
            .unwrap();
        let job = PaneJob::attach(parent.id()).expect("attach");
        parent.wait().unwrap();
        std::thread::sleep(std::time::Duration::from_millis(500));
        let pids = job.pids();
        assert!(!pids.is_empty(), "the orphaned ping should still be in the job");
        for pid in pids {
            unsafe {
                let h = OpenProcess(PROCESS_TERMINATE, 0, pid);
                if !h.is_null() {
                    windows_sys::Win32::System::Threading::TerminateProcess(h, 0);
                    CloseHandle(h);
                }
            }
        }
    }
}
