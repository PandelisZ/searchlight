// macOS owns the login item. Never persist a second, possibly stale preference.
use objc2_foundation::{NSAppleEventDescriptor, NSAppleEventManager, NSBundle};
use objc2_service_management::{SMAppService, SMAppServiceStatus};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    Off,
    On,
    Approval,
    Unavailable,
}

impl From<SMAppServiceStatus> for State {
    fn from(status: SMAppServiceStatus) -> Self {
        match status {
            // For the main app macOS can report NotFound until its first
            // registration. The native register call still works in this state.
            SMAppServiceStatus::NotRegistered | SMAppServiceStatus::NotFound => Self::Off,
            SMAppServiceStatus::Enabled => Self::On,
            SMAppServiceStatus::RequiresApproval => Self::Approval,
            _ => Self::Unavailable,
        }
    }
}

impl State {
    pub fn label(self) -> &'static str {
        match self {
            Self::Off => "Off",
            Self::On => "On",
            Self::Approval => "Allow in macOS ↗",
            Self::Unavailable => "Unavailable",
        }
    }

    pub fn read() -> Self {
        // A raw cargo executable has no app identity to register.
        if NSBundle::mainBundle().bundleIdentifier().is_none() {
            return Self::Unavailable;
        }
        // SAFETY: Called on the app's main thread with the system's own service.
        unsafe { SMAppService::mainAppService().status().into() }
    }

    pub fn toggle(&mut self) -> String {
        // SAFETY: Only the current signed app is targeted. The bindings handle
        // the NSError out parameter and retain the service throughout the call.
        let result = unsafe {
            match *self {
                Self::On => SMAppService::mainAppService().unregisterAndReturnError(),
                Self::Off => SMAppService::mainAppService().registerAndReturnError(),
                Self::Approval => {
                    SMAppService::openSystemSettingsLoginItems();
                    return "Allow Searchlight in Login Items in System Settings.".into();
                }
                Self::Unavailable => {
                    return "Open the signed Searchlight.app to manage login items.".into();
                }
            }
        };
        *self = Self::read();
        if *self == Self::Approval {
            return "Select Allow in macOS to approve Searchlight in Login Items.".into();
        }
        if let Err(error) = result {
            return error.localizedDescription().to_string();
        }
        match *self {
            Self::On => "Searchlight will start in the background when you log in.",
            Self::Off => "Searchlight will no longer open at login.",
            _ => "Check Login Items in System Settings.",
        }
        .into()
    }
}

// Apple Event constants from AERegistry.h. Read the launch event before GPUI
// yields to the run loop. A manual launch should still show the search panel.
const OPEN_APPLICATION: u32 = u32::from_be_bytes(*b"oapp");
const PROPERTY_DATA: u32 = u32::from_be_bytes(*b"prdt");
const LOGIN_ITEM: u32 = u32::from_be_bytes(*b"lgit");

fn login_event(event: &NSAppleEventDescriptor) -> bool {
    event.eventID() == OPEN_APPLICATION
        && event
            .paramDescriptorForKeyword(PROPERTY_DATA)
            .is_some_and(|value| value.enumCodeValue() == LOGIN_ITEM)
}

pub fn launched_at_login() -> bool {
    NSAppleEventManager::sharedAppleEventManager()
        .currentAppleEvent()
        .as_deref()
        .is_some_and(login_event)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn approval_is_not_enabled() {
        assert_eq!(
            State::from(SMAppServiceStatus::RequiresApproval),
            State::Approval
        );
        assert_eq!(State::from(SMAppServiceStatus::Enabled), State::On);
        assert_eq!(State::from(SMAppServiceStatus::NotRegistered), State::Off);
        assert_eq!(State::from(SMAppServiceStatus::NotFound), State::Off);
        assert_eq!(State::from(SMAppServiceStatus(99)), State::Unavailable);
    }

    #[test]
    fn only_login_launches_start_hidden() {
        let event = NSAppleEventDescriptor::appleEventWithEventClass_eventID_targetDescriptor_returnID_transactionID(
            u32::from_be_bytes(*b"aevt"), OPEN_APPLICATION, None, -1, 0);
        assert!(!login_event(&event));
        for (code, expected) in [(LOGIN_ITEM, true), (u32::from_be_bytes(*b"svit"), false)] {
            event.setParamDescriptor_forKeyword(
                &NSAppleEventDescriptor::descriptorWithEnumCode(code),
                PROPERTY_DATA,
            );
            assert_eq!(login_event(&event), expected);
        }
    }
}
