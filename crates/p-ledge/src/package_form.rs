//! What the package of a release fixes in pledge (`adr/mac-holder-binds-each-request-to-pledge.md`, "The package's
//! part"): the key holder and the dialog program. A pledge that `ci/package/package.sh` built as a Mac release has the
//! holder identifier and the dialog's path built in (`build.rs`: `PLEDGE_PACKAGE_HOLDER_ID` and `PLEDGE_PACKAGE_DIALOG`),
//! always uses them, and does not start without them. `config.json` is the person's file, and a program of the same
//! account can take `key_holder_service` and `dialog` out of it, so that pledge would start with keys in files, which any
//! program of the account can read; here it cannot turn them off, nor name another holder or another program. A build
//! from the checkout has neither value and keeps the choice by `config.json` (`SPEC.md`, section 8).

use std::path::PathBuf;

use crate::config::Config as Settings;
use crate::error::{Error, Result};

/// What a release's package fixes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Fixed {
    /// The Mac key holder's identifier: its two services are `<identifier>.asking` and `<identifier>.automatic`.
    pub holder: String,
    /// The dialog program's absolute path; root owns it and every directory above it.
    pub dialog: PathBuf,
}

/// What this build fixes: `None` for a build from the checkout.
#[must_use]
pub fn built() -> Option<Fixed> {
    let (holder, dialog) = (env!("PACKAGE_HOLDER_ID"), env!("PACKAGE_DIALOG"));
    (!holder.is_empty()).then(|| Fixed { holder: holder.to_owned(), dialog: PathBuf::from(dialog) })
}

/// `settings` as a pledge that `fixed` is built into reads them: the holder's service and the dialog are the built-in
/// ones. A member of `config.json` that names the key holder as a program, or another service or dialog than the built-in
/// one, is refused, so that the file can neither turn them off nor name a program of the person's own; a member with the
/// built-in value is no harm and is taken as it stands.
///
/// # Errors
///
/// [`Error::Refused`] naming the member.
pub fn apply(mut settings: Settings, fixed: &Fixed) -> Result<Settings> {
    let refuse = |member: &str, what: &str| {
        Error::Refused(format!(
            "{member} in config.json: {what}. This pledge is a release's: its key holder and its dialog program are \
             built into it, and config.json cannot turn them off or name others. Take the member out of config.json"
        ))
    };
    if settings.key_holder.is_some() {
        return Err(refuse("key_holder", "it names a key holder program"));
    }
    if settings.key_holder_service.as_deref().is_some_and(|named| named != fixed.holder) {
        return Err(refuse("key_holder_service", "it names another key holder than the one built in"));
    }
    if settings.dialog.as_ref().is_some_and(|named| *named != fixed.dialog) {
        return Err(refuse("dialog", "it names another dialog program than the one built in"));
    }
    settings.key_holder_service = Some(fixed.holder.clone());
    settings.dialog = Some(fixed.dialog.clone());
    settings.fixed_by_package = true;
    Ok(settings)
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::*;

    fn fixed() -> Fixed {
        Fixed {
            holder: "org.example.pledge.holder".into(),
            dialog: PathBuf::from("/usr/local/libexec/pledge/pledge-dialog"),
        }
    }

    fn said(settings: Settings) -> String {
        apply(settings, &fixed()).expect_err("refused").to_string()
    }

    /// The decision of 2026-12-02: with no `config.json` member at all a release's pledge uses the built-in holder and
    /// dialog, and it says so in what it carries on.
    #[test]
    fn a_release_without_members_in_config_json_uses_the_built_in_holder_and_dialog() {
        let settings = apply(Settings::default(), &fixed()).expect("applies");
        assert_eq!(settings.key_holder_service.as_deref(), Some("org.example.pledge.holder"));
        assert_eq!(settings.dialog.as_deref(), Some(Path::new("/usr/local/libexec/pledge/pledge-dialog")));
        assert!(settings.key_holder.is_none() && settings.fixed_by_package);
    }

    /// What `config.json` cannot do: name a program as the holder, name another service or another dialog.
    #[test]
    fn config_json_cannot_turn_the_built_in_holder_and_dialog_off() {
        let holder_program = Settings { key_holder: Some("/opt/p/holder".into()), ..Settings::default() };
        assert!(said(holder_program).contains("key_holder in config.json"));
        let service = Settings { key_holder_service: Some("org.example.other.holder".into()), ..Settings::default() };
        let said_of_service = said(service);
        assert!(
            said_of_service.contains("key_holder_service in config.json") && said_of_service.contains("built into it")
        );
        let dialog = Settings { dialog: Some("/Users/kim/dialog".into()), ..Settings::default() };
        assert!(said(dialog).contains("dialog in config.json"));
    }

    /// The same values as the built-in ones are no harm: a `config.json` written by hand for a checkout's build still
    /// starts a release's pledge.
    #[test]
    fn config_json_with_the_built_in_values_is_taken_as_it_stands() {
        let same = Settings {
            key_holder_service: Some("org.example.pledge.holder".into()),
            dialog: Some("/usr/local/libexec/pledge/pledge-dialog".into()),
            ..Settings::default()
        };
        assert!(apply(same, &fixed()).is_ok());
    }

    /// A build from the checkout fixes nothing, so that `config.json` keeps the choice there.
    #[test]
    fn a_build_from_the_checkout_fixes_nothing() {
        assert_eq!(built(), None);
    }
}
