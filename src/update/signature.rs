//! Authenticode checks for downloaded updates.
//!
//! A SHA-256 checksum published next to a release only proves the download matches *that*
//! release page. Once the app itself is code-signed we can do better: an update must carry a valid
//! signature from the same publisher as the running app, so someone who tampers with GitHub release
//! assets still cannot get a binary accepted without the signing key.
//!
//! Windows does the verification (`Get-AuthenticodeSignature`, which uses WinVerifyTrust); we only
//! decide what to require:
//!
//! * running app **unsigned** (development and early pre-release builds): nothing extra is required,
//!   the checksum check is all there is;
//! * running app **signed and valid**: the update must be valid and signed by the same subject;
//! * anything else (signed but untrusted, tampered, PowerShell unavailable): refuse and explain,
//!   so the user can download the new version by hand.

use std::path::Path;

use super::UpdateError;

/// What Windows says about a file's signature.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SignatureInfo {
    /// `Valid`, `NotSigned`, `HashMismatch`, `NotTrusted`, ...
    pub status: String,
    /// Subject of the signing certificate, when there is one.
    pub subject: Option<String>,
}

/// What a candidate update has to satisfy.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Policy {
    /// The running app is unsigned, so there is no publisher to match.
    ChecksumOnly,
    /// Must be validly signed by exactly this certificate subject.
    Publisher(String),
}

/// Parse `Status|Subject` as printed by [`inspect`]'s PowerShell snippet.
pub fn parse_output(output: &str) -> Option<SignatureInfo> {
    let line = output.lines().map(str::trim).find(|l| !l.is_empty())?;
    let (status, subject) = line.split_once('|')?;
    let subject = subject.trim();
    Some(SignatureInfo {
        status: status.trim().to_string(),
        subject: (!subject.is_empty()).then(|| subject.to_string()),
    })
}

/// Work out the requirement from the running app's own signature.
pub fn policy_for(running: &SignatureInfo) -> Result<Policy, UpdateError> {
    match (running.status.as_str(), &running.subject) {
        ("NotSigned", _) => Ok(Policy::ChecksumOnly),
        ("Valid", Some(subject)) => Ok(Policy::Publisher(subject.clone())),
        (status, _) => Err(UpdateError::BadSignature(format!(
            "this copy of R6Fixer has a signature Windows does not accept ({status}), so updates cannot be \
             checked against it"
        ))),
    }
}

/// Does `candidate` satisfy `policy`?
pub fn check(policy: &Policy, candidate: &SignatureInfo) -> Result<(), UpdateError> {
    let Policy::Publisher(expected) = policy else {
        return Ok(());
    };
    match (candidate.status.as_str(), &candidate.subject) {
        ("Valid", Some(subject)) if subject == expected => Ok(()),
        ("Valid", Some(subject)) => {
            Err(UpdateError::BadSignature(format!("the update is signed by '{subject}', not by '{expected}'")))
        }
        ("NotSigned", _) => Err(UpdateError::BadSignature("the update is not signed".into())),
        (status, _) => Err(UpdateError::BadSignature(format!("the update's signature is not valid ({status})"))),
    }
}

#[cfg(windows)]
pub fn inspect(path: &Path) -> Result<SignatureInfo, UpdateError> {
    use std::time::Duration;

    use crate::system::run::powershell;

    // Single-quoted PowerShell string: the only character that needs escaping is the quote.
    let quoted = path.to_string_lossy().replace('\'', "''");
    let script = format!(
        "$s = Get-AuthenticodeSignature -LiteralPath '{quoted}'; \
         Write-Output (\"$($s.Status)|$($s.SignerCertificate.Subject)\")"
    );
    let (ok, output) = powershell(&script, Duration::from_secs(60));
    if !ok {
        return Err(UpdateError::BadSignature(format!("could not read the signature of {}: {output}", path.display())));
    }
    parse_output(&output)
        .ok_or_else(|| UpdateError::BadSignature(format!("unexpected signature check output: {output}")))
}

#[cfg(not(windows))]
pub fn inspect(_path: &Path) -> Result<SignatureInfo, UpdateError> {
    Err(UpdateError::Unsupported("signature checks are only available on Windows"))
}

/// Verify a downloaded update against the running app's signature (see the module docs).
/// On platforms without Authenticode there is nothing to verify and installing is refused later
/// anyway, so this passes.
pub fn verify_download(downloaded: &Path) -> Result<(), UpdateError> {
    if !cfg!(windows) {
        return Ok(());
    }
    let exe = std::env::current_exe().map_err(|e| UpdateError::Io(e.to_string()))?;
    let policy = policy_for(&inspect(&exe)?)?;
    if policy == Policy::ChecksumOnly {
        return Ok(());
    }
    check(&policy, &inspect(downloaded)?)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn info(status: &str, subject: Option<&str>) -> SignatureInfo {
        SignatureInfo { status: status.into(), subject: subject.map(str::to_string) }
    }

    const SUBJECT: &str = "CN=SignPath Foundation, O=SignPath Foundation, L=Lewes, S=Delaware, C=US";

    #[test]
    fn parses_powershell_output() {
        assert_eq!(parse_output(&format!("Valid|{SUBJECT}\r\n")), Some(info("Valid", Some(SUBJECT))));
        assert_eq!(parse_output("NotSigned|\n"), Some(info("NotSigned", None)));
        assert_eq!(parse_output("\n\nHashMismatch|CN=x\n").unwrap().status, "HashMismatch");
        assert_eq!(parse_output(""), None);
        assert_eq!(parse_output("no separator"), None);
    }

    #[test]
    fn an_unsigned_app_requires_only_the_checksum() {
        let policy = policy_for(&info("NotSigned", None)).unwrap();
        assert_eq!(policy, Policy::ChecksumOnly);
        assert!(check(&policy, &info("NotSigned", None)).is_ok(), "an unsigned build can update to an unsigned one");
        assert!(check(&policy, &info("Valid", Some(SUBJECT))).is_ok(), "...and to the first signed one");
    }

    #[test]
    fn a_signed_app_pins_its_publisher() {
        let policy = policy_for(&info("Valid", Some(SUBJECT))).unwrap();
        assert_eq!(policy, Policy::Publisher(SUBJECT.into()));
        assert!(check(&policy, &info("Valid", Some(SUBJECT))).is_ok());
    }

    #[test]
    fn a_signed_app_refuses_anything_else() {
        let policy = Policy::Publisher(SUBJECT.into());
        let refused =
            |candidate: SignatureInfo| matches!(check(&policy, &candidate), Err(UpdateError::BadSignature(_)));
        assert!(refused(info("NotSigned", None)), "unsigned");
        assert!(refused(info("Valid", Some("CN=Someone Else"))), "valid signature, wrong publisher");
        assert!(refused(info("HashMismatch", Some(SUBJECT))), "file changed after signing");
        assert!(refused(info("NotTrusted", Some(SUBJECT))), "chain not trusted");
        assert!(refused(info("Valid", None)), "no subject to compare");
    }

    #[test]
    fn an_app_whose_own_signature_is_broken_cannot_vouch_for_updates() {
        for status in ["HashMismatch", "NotTrusted", "UnknownError"] {
            assert!(matches!(policy_for(&info(status, Some(SUBJECT))), Err(UpdateError::BadSignature(_))), "{status}");
        }
    }
}
