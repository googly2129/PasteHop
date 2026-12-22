//! Windows blocks phones from reaching the app unless a firewall rule allows it.
//! The usual prompt is easy to miss, so the app can check and repair the rule.

/// Passed to a second, elevated copy of the app that only repairs the rule.
pub const REPAIR_FLAG: &str = "--allow-through-firewall";

#[cfg(windows)]
mod windows {
    use std::{io, os::windows::process::CommandExt, process::Command};

    use windows_sys::Win32::{
        Foundation::CloseHandle,
        System::Threading::{GetExitCodeProcess, WaitForSingleObject, INFINITE},
        UI::{
            Shell::{ShellExecuteExW, SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW},
            WindowsAndMessaging::SW_HIDE,
        },
    };
    use winreg::{enums::HKEY_LOCAL_MACHINE, RegKey};

    const RULES: &str =
        r"SYSTEM\CurrentControlSet\Services\SharedAccess\Parameters\FirewallPolicy\FirewallRules";
    const NO_WINDOW: u32 = 0x0800_0000;

    fn exe() -> io::Result<String> {
        Ok(std::env::current_exe()?.to_string_lossy().into_owned())
    }

    /// True when a rule lets phones in and no rule blocks them. A block always wins.
    pub fn is_open() -> bool {
        let Ok(exe) = exe() else { return true };
        // If the rules cannot be read, stay quiet rather than raise a false alarm.
        let Ok(key) = RegKey::predef(HKEY_LOCAL_MACHINE).open_subkey(RULES) else { return true };
        let rules = key.enum_values().flatten().map(|(_, value)| value.to_string());
        judge(rules, &exe)
    }

    pub(super) fn judge(rules: impl Iterator<Item = String>, exe: &str) -> bool {
        let mut allowed = false;
        for rule in rules {
            let has = |field: &str| rule.split('|').any(|f| f.eq_ignore_ascii_case(field));
            if !has(&format!("App={exe}")) || !has("Active=TRUE") || !has("Dir=In") {
                continue;
            }
            if has("Action=Block") {
                return false;
            }
            allowed |= has("Action=Allow");
        }
        allowed
    }

    /// Asks Windows for admin rights and repairs the rule in a second copy of the app.
    pub fn ask_to_open() -> io::Result<()> {
        let wide = |s: &str| s.encode_utf16().chain([0]).collect::<Vec<u16>>();
        let (verb, file, args) = (wide("runas"), wide(&exe()?), wide(super::REPAIR_FLAG));
        // SAFETY: the strings outlive the call, and the handle is closed exactly once.
        unsafe {
            let mut info: SHELLEXECUTEINFOW = std::mem::zeroed();
            info.cbSize = size_of::<SHELLEXECUTEINFOW>() as u32;
            info.fMask = SEE_MASK_NOCLOSEPROCESS;
            info.lpVerb = verb.as_ptr();
            info.lpFile = file.as_ptr();
            info.lpParameters = args.as_ptr();
            info.nShow = SW_HIDE;
            if ShellExecuteExW(&mut info) == 0 {
                return Err(io::Error::last_os_error());
            }
            let mut code = 1;
            WaitForSingleObject(info.hProcess, INFINITE);
            GetExitCodeProcess(info.hProcess, &mut code);
            CloseHandle(info.hProcess);
            if code == 0 { Ok(()) } else { Err(io::Error::other("the rule was not changed")) }
        }
    }

    /// Runs elevated. Replaces every rule for this app with one that only
    /// lets in devices on the same local network.
    pub fn repair() -> io::Result<()> {
        let program = format!("program={}", exe()?);
        let netsh = |args: &[&str]| {
            let system = std::env::var("SystemRoot").unwrap_or_else(|_| r"C:\Windows".into());
            Command::new(format!(r"{system}\System32\netsh.exe"))
                .args(["advfirewall", "firewall"])
                .args(args)
                .creation_flags(NO_WINDOW)
                .status()
        };
        // Fails when there is nothing to delete, which is fine.
        netsh(&["delete", "rule", "name=all", &program])?;
        let added = netsh(&[
            "add", "rule", "name=PasteHop", "dir=in", "action=allow", &program,
            "profile=any", "remoteip=localsubnet", "enable=yes",
        ])?;
        if added.success() { Ok(()) } else { Err(io::Error::other("netsh failed")) }
    }
}

#[cfg(windows)]
pub use windows::{ask_to_open, is_open, repair};

#[cfg(not(windows))]
mod other {
    pub fn is_open() -> bool {
        true
    }
    pub fn ask_to_open() -> std::io::Result<()> {
        Ok(())
    }
    pub fn repair() -> std::io::Result<()> {
        Ok(())
    }
}

#[cfg(not(windows))]
pub use other::{ask_to_open, is_open, repair};

#[cfg(all(test, windows))]
mod tests {
    use super::windows::judge;

    const EXE: &str = r"C:\Apps\PasteHop\pastehop.exe";

    fn rule(action: &str, active: &str, app: &str) -> String {
        format!("v2.33|Action={action}|Active={active}|Dir=In|Protocol=6|Profile=Public|App={app}|Name=PasteHop|")
    }

    #[test]
    fn needs_an_allow_and_no_block() {
        let check = |rules: &[String]| judge(rules.iter().cloned(), EXE);
        assert!(!check(&[]));
        assert!(check(&[rule("Allow", "TRUE", &EXE.to_lowercase())]));
        assert!(!check(&[rule("Allow", "TRUE", EXE), rule("Block", "TRUE", EXE)]));
        assert!(check(&[rule("Allow", "TRUE", EXE), rule("Block", "FALSE", EXE)]));
        assert!(!check(&[rule("Allow", "TRUE", r"C:\Other\app.exe")]));
    }
}
