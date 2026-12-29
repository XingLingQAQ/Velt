//! Kernel memory list control operations via `NtSetSystemInformation`.

use windows::Win32::Security::{SE_INCREASE_QUOTA_NAME, SE_PROF_SINGLE_PROCESS_NAME};

use crate::CoreError;
use crate::memory::{combine_physical_memory, set_memory_list};
use crate::plus::process_power::acquire_privilege;

const MEMORY_EMPTY_WORKING_SETS: u32 = 2;
const MEMORY_FLUSH_MODIFIED_LIST: u32 = 3;
const MEMORY_PURGE_STANDBY_LIST: u32 = 4;
const MEMORY_PURGE_LOW_PRIORITY_STANDBY_LIST: u32 = 5;

const STATUS_ACCESS_DENIED: i32 = 0xc000_0022_u32 as i32;
const STATUS_PRIVILEGE_NOT_HELD: i32 = 0xc000_0061_u32 as i32;

/// Explicit Windows memory-list control commands exposed by Velt+.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MemoryListCommand {
    /// `MemoryEmptyWorkingSets` (2): trims working sets across user/system processes.
    EmptyWorkingSets,
    /// `MemoryFlushModifiedList` (3): writes dirty modified pages out to disk/pagefile.
    FlushModifiedList,
    /// `MemoryPurgeStandbyList` (4): purges all standby pages to the free list.
    PurgeStandbyList,
    /// `MemoryPurgeLowPriorityStandbyList` (5): purges only priority-0 standby pages.
    PurgeLowPriorityStandbyList,
    /// `SystemCombinePhysicalMemoryInformation` (130): triggers physical page combining.
    CombinePhysicalMemory,
}

impl MemoryListCommand {
    pub const fn as_u8(self) -> u8 {
        match self {
            Self::EmptyWorkingSets => 2,
            Self::FlushModifiedList => 3,
            Self::PurgeStandbyList => 4,
            Self::PurgeLowPriorityStandbyList => 5,
            Self::CombinePhysicalMemory => 130,
        }
    }

    pub const fn from_u8(code: u8) -> Option<Self> {
        match code {
            2 => Some(Self::EmptyWorkingSets),
            3 => Some(Self::FlushModifiedList),
            4 => Some(Self::PurgeStandbyList),
            5 => Some(Self::PurgeLowPriorityStandbyList),
            130 => Some(Self::CombinePhysicalMemory),
            _ => None,
        }
    }
}

fn map_nt_error(status: i32) -> CoreError {
    if status == STATUS_ACCESS_DENIED || status == STATUS_PRIVILEGE_NOT_HELD {
        CoreError::AccessDenied
    } else {
        CoreError::NtStatus(status)
    }
}

/// Executes a single Windows memory-list or page-combining command.
///
/// Requires `SeProfileSingleProcessPrivilege` (typically held by elevated administrators
/// and `LocalSystem` services).
pub fn execute_memory_list_command(cmd: MemoryListCommand) -> Result<(), CoreError> {
    let _prof_guard = acquire_privilege(SE_PROF_SINGLE_PROCESS_NAME);
    let _quota_guard = acquire_privilege(SE_INCREASE_QUOTA_NAME);

    let res = match cmd {
        MemoryListCommand::EmptyWorkingSets => set_memory_list(MEMORY_EMPTY_WORKING_SETS),
        MemoryListCommand::FlushModifiedList => set_memory_list(MEMORY_FLUSH_MODIFIED_LIST),
        MemoryListCommand::PurgeStandbyList => set_memory_list(MEMORY_PURGE_STANDBY_LIST),
        MemoryListCommand::PurgeLowPriorityStandbyList => {
            set_memory_list(MEMORY_PURGE_LOW_PRIORITY_STANDBY_LIST)
        }
        MemoryListCommand::CombinePhysicalMemory => combine_physical_memory(),
    };
    res.map_err(map_nt_error)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn memory_list_command_wire_codes_round_trip() {
        for cmd in [
            MemoryListCommand::EmptyWorkingSets,
            MemoryListCommand::FlushModifiedList,
            MemoryListCommand::PurgeStandbyList,
            MemoryListCommand::PurgeLowPriorityStandbyList,
            MemoryListCommand::CombinePhysicalMemory,
        ] {
            assert_eq!(MemoryListCommand::from_u8(cmd.as_u8()), Some(cmd));
        }
        assert_eq!(MemoryListCommand::from_u8(0), None);
        assert_eq!(MemoryListCommand::from_u8(99), None);
    }

    #[test]
    fn map_nt_error_maps_privilege_denials_to_access_denied() {
        assert!(matches!(
            map_nt_error(STATUS_ACCESS_DENIED),
            CoreError::AccessDenied
        ));
        assert!(matches!(
            map_nt_error(STATUS_PRIVILEGE_NOT_HELD),
            CoreError::AccessDenied
        ));
        assert!(matches!(
            map_nt_error(0xc000_000d_u32 as i32),
            CoreError::NtStatus(s) if s == 0xc000_000d_u32 as i32
        ));
    }
}
