//! Apple USB setup is independent of the capture process. A missing or
//! untrusted phone alone is never evidence that software needs installing.
#[cfg(windows)]
mod windows;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Service {
    #[default]
    Unknown,
    Missing,
    Stopped,
    Pending,
    Running,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Status {
    pub service: Service,
    /// Present Apple mobile USB nodes. None means enumeration was unavailable.
    pub usb: Option<usize>,
    /// Windows Configuration Manager problem code on the device or mux interface.
    pub problem: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    Install,
    Start,
    Driver,
    WindowsUpdate,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    Changed,
    Verify,
    Store,
    Update,
    Reboot,
    Cancelled,
}

impl Status {
    pub fn attached(self) -> bool {
        self.usb.is_some_and(|n| n > 0)
    }

    pub fn action(self, mux_ok: bool, usb_ok: bool) -> Option<Action> {
        if usb_ok {
            return None;
        }
        // A working custom usbmux transport also takes precedence over SCM.
        match self.service {
            Service::Missing if !mux_ok => Some(Action::Install),
            Service::Stopped if !mux_ok => Some(Action::Start),
            Service::Running if self.attached() => match self.problem {
                18 | 28 => Some(Action::Driver),
                10 | 31 | 37 | 39 | 43 | 52 => Some(Action::WindowsUpdate),
                _ => None,
            },
            _ => None,
        }
    }
}

#[cfg(any(windows, test))]
fn mobile_usb(id: &str) -> bool {
    // Only normal mobile products and their mux interface. Exclude Apple
    // keyboards, watches, recovery/DFU, the camera and the tethering NIC.
    let mut fields = id.split('\\');
    let (Some(bus), Some(hw), Some(_)) = (fields.next(), fields.next(), fields.next()) else {
        return false;
    };
    let hw = hw.to_ascii_uppercase();
    let Some(pid) = hw.strip_prefix("VID_05AC&PID_") else {
        return false;
    };
    let pid = pid.strip_suffix("&MI_01").unwrap_or(pid);
    bus.eq_ignore_ascii_case("USB")
        && pid.len() == 4
        && matches!(u16::from_str_radix(pid, 16), Ok(0x1290..=0x12ac))
}

/// No commands, network traffic, pairing or elevation during detection.
#[cfg(windows)]
pub use windows::inspect;

#[cfg(not(windows))]
pub fn inspect() -> Status {
    Status::default()
}

/// Called only for an explicit user action. Re-read the hardware before
/// launching anything, including if a phone was unplugged during the prompt.
pub fn run(action: Action, expected: Status) -> anyhow::Result<Outcome> {
    run_checked(action, expected, inspect(), |action| {
        #[cfg(windows)]
        return windows::execute(action);
        #[cfg(not(windows))]
        anyhow::bail!("当前系统不支持 Windows 设备安装操作 {action:?}")
    })
}

fn run_checked(
    action: Action,
    expected: Status,
    current: Status,
    launch: impl FnOnce(Action) -> anyhow::Result<Outcome>,
) -> anyhow::Result<Outcome> {
    if current != expected || current.action(false, false) != Some(action) {
        return Ok(Outcome::Changed);
    }
    launch(action)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn matches_only_mobile_usb() {
        assert!(mobile_usb(r"USB\VID_05ac&PID_12a8\phone"));
        assert!(mobile_usb(r"USB\VID_05ac&PID_12AB&MI_01\tablet"));
        for id in [
            r"USB\VID_05AC&PID_12AF\watch",
            r"USB\VID_05AC&PID_12B0\speaker",
            r"USB\VID_05AC&PID_1227\dfu",
            r"USB\VID_05AC&PID_1281\recovery",
            r"USB\VID_05AC&PID_0267\keyboard",
            r"USB\VID_05AC&PID_12A8&MI_00\photos",
            r"USB\VID_05AC&PID_12A8&MI_02\ethernet",
            r"USB\VID_0000&PID_12A8\other",
            r"ROOT\VID_05AC&PID_12A8\other",
            r"USB\VID_05AC&PID_12A81\other",
        ] {
            assert!(!mobile_usb(id), "{id}");
        }
    }

    #[test]
    fn remedies_require_positive_evidence() {
        let mut state = Status {
            usb: Some(1),
            ..Default::default()
        };
        for (service, action) in [
            (Service::Unknown, None),
            (Service::Pending, None),
            (Service::Running, None),
            (Service::Missing, Some(Action::Install)),
            (Service::Stopped, Some(Action::Start)),
        ] {
            state.service = service;
            assert_eq!(state.action(false, false), action);
            assert_eq!(state.action(true, false), None);
        }
        state.service = Service::Running;
        for (code, action) in [
            (0, None),
            (14, None),
            (22, None),
            (28, Some(Action::Driver)),
            (18, Some(Action::Driver)),
            (43, Some(Action::WindowsUpdate)),
        ] {
            state.problem = code;
            assert_eq!(state.action(true, false), action);
            assert_eq!(state.action(true, true), None);
        }
        state.usb = None;
        assert_eq!(state.action(false, false), None);
    }

    #[test]
    fn stale_consent_never_changes_the_machine() {
        let missing = Status {
            service: Service::Missing,
            usb: Some(1),
            problem: 28,
        };
        let ok = Status {
            service: Service::Running,
            ..missing
        };
        let gone = Status {
            usb: Some(0),
            ..missing
        };
        for (now, action) in [
            (gone, Action::Install),
            (ok, Action::Install),
            (missing, Action::Start),
        ] {
            assert_eq!(
                run_checked(action, missing, now, |_| panic!("unexpected launch")).unwrap(),
                Outcome::Changed
            );
        }
        assert_eq!(
            run_checked(Action::Install, missing, missing, |a| {
                assert_eq!(a, Action::Install);
                Ok(Outcome::Store)
            })
            .unwrap(),
            Outcome::Store
        );
    }
}
