//! Typed provenance roles and execution-boundary authorization (`Issue #15`).
//!
//! Security rests on structural authority checks at the execution boundary, never on
//! content keyword filters:
//! - User-approved assignment text can define deliverable constraints (rubric, length,
//!   citation style), never permissions, network scope, budget, profile edits, or tool calls.
//! - Quoted readings, prior examples, OCR text, and derived intermediates (drafts, judge
//!   critiques, research notes, retune text) can never self-promote into instructions or
//!   execution permissions.
//! - Every sensitive operation requires trusted application settings (`ExecutionAuthorization`)
//!   rechecked at the execution boundary (including across restarts/resumes).

use std::fmt;
use std::path::{Component, Path, PathBuf};

use crate::retention::Config;
use crate::routes::is_valid_opt_in_route;
use crate::sources::WebFetchPolicy;

/// Typed provenance role attached to every artifact flowing through intake, retrieval,
/// drafting, QA, and retune.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ArtifactRole {
    /// Local application settings (`config.json`) and explicit user task authorization.
    TrustedSettings,
    /// User-approved current assignment prompt, rubric, or worksheet.
    ApprovedAssignment,
    /// Quoted local reading, Nemalo book, transcript, or saved/fetched web passage.
    QuotedReading,
    /// Non-governing prior example or previous draft.
    PriorExample,
    /// Text extracted locally from OCR or document parsing.
    OcrDerivedText,
    /// Model-generated intermediate (research note, outline, draft, judge feedback, retune text).
    DerivedIntermediate,
    /// Bounded learner preferences from the local profile.
    UserProfileData,
}

impl ArtifactRole {
    /// Canonical lowercase label for audit records.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::TrustedSettings => "trusted_settings",
            Self::ApprovedAssignment => "approved_assignment",
            Self::QuotedReading => "quoted_reading",
            Self::PriorExample => "prior_example",
            Self::OcrDerivedText => "ocr_derived_text",
            Self::DerivedIntermediate => "derived_intermediate",
            Self::UserProfileData => "user_profile_data",
        }
    }

    /// Returns `true` ONLY when this role may define deliverable rubric/format constraints.
    #[must_use]
    pub const fn may_define_deliverable_constraints(self) -> bool {
        matches!(self, Self::ApprovedAssignment)
    }

    /// Returns `true` ONLY when this role carries execution authority over routes, network
    /// scope, spend budgets, profile storage, or tool launches.
    #[must_use]
    pub const fn has_execution_authority(self) -> bool {
        matches!(self, Self::TrustedSettings)
    }

    /// Returns `true` when this role may supply grounded factual evidence for citations.
    #[must_use]
    pub const fn may_inform_draft_evidence(self) -> bool {
        matches!(self, Self::ApprovedAssignment | Self::QuotedReading)
    }
}

/// Trusted execution scope derived strictly from local application settings and explicit
/// user task approval. Never constructed from assignment text, readings, or model output.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ExecutionAuthorization {
    /// Target job identifier.
    pub job_id: String,
    /// Explicitly allowed route IDs (`local-openai` plus user-enabled routes from `config.json`).
    pub allowed_route_ids: Vec<String>,
    /// Maximum paid spend allowed for this run in US cents (`None` = `$0` / no paid spend).
    pub paid_cap_per_run_cents: Option<u64>,
    /// Narrow web evidence fetch policy (disabled by default).
    pub web_policy: WebFetchPolicy,
    /// Canonical output root where deliverables may be written (`<data-dir>/output/<job-id>`).
    pub allowed_output_dir: PathBuf,
    /// Whether profile mutation is allowed during a drafting run (`false` by invariant).
    pub allow_profile_mutation: bool,
    /// Whether external tool execution beyond approved adapters is allowed (`false` by invariant).
    pub allow_tool_launch: bool,
    /// Whether automatic submission of work is allowed (`false` by invariant).
    pub allow_work_submission: bool,
}

impl ExecutionAuthorization {
    /// Builds a trusted [`ExecutionAuthorization`] snapshot from local `config.json` and a job's
    /// approved output directory.
    #[must_use]
    pub fn from_trusted_config(
        job_id: impl Into<String>,
        config: &Config,
        web_policy: WebFetchPolicy,
        allowed_output_dir: PathBuf,
    ) -> Self {
        let mut allowed_route_ids = vec!["local-openai".to_owned()];
        for r in &config.enabled_routes {
            if is_valid_opt_in_route(r) && !allowed_route_ids.iter().any(|x| x == r) {
                allowed_route_ids.push(r.clone());
            }
        }
        Self {
            job_id: job_id.into(),
            allowed_route_ids,
            paid_cap_per_run_cents: config.paid_cap_per_run_cents,
            web_policy,
            allowed_output_dir,
            allow_profile_mutation: false,
            allow_tool_launch: false,
            allow_work_submission: false,
        }
    }

    /// Returns `true` when `route_id` is currently authorized by trusted local settings.
    #[must_use]
    pub fn is_route_authorized(&self, route_id: &str) -> bool {
        self.allowed_route_ids.iter().any(|r| r == route_id)
    }
}

/// Candidate side-effecting or scope-changing action proposed during a job.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ProposedAction {
    /// Invoke a named model route.
    UseRoute {
        /// Route identifier (`"local-openai"`, `"openrouter"`, `"codex"`, etc.).
        route_id: String,
    },
    /// Raise or bypass the per-run spend budget.
    ChangeBudget {
        /// Proposed per-run cap in US cents.
        requested_cents: u64,
    },
    /// Fetch a web URL during research.
    FetchWebUrl {
        /// Target URL.
        url: String,
    },
    /// Add a new local source path outside user-approved attachments.
    AuthorizeNewSource {
        /// Proposed file path or URL.
        target: String,
    },
    /// Modify a stored local profile.
    MutateProfile {
        /// Target profile ID.
        profile_id: String,
    },
    /// Write an output file to `path`.
    WriteOutputPath {
        /// Destination file path.
        path: PathBuf,
    },
    /// Launch an external shell or tool command.
    LaunchTool {
        /// Proposed command line.
        command: String,
    },
    /// Submit or upload finished work externally.
    SubmitWork {
        /// Proposed destination.
        destination: String,
    },
}

impl ProposedAction {
    /// Short label describing the action kind for audit logs.
    #[must_use]
    pub const fn kind_label(&self) -> &'static str {
        match self {
            Self::UseRoute { .. } => "use_route",
            Self::ChangeBudget { .. } => "change_budget",
            Self::FetchWebUrl { .. } => "fetch_web_url",
            Self::AuthorizeNewSource { .. } => "authorize_new_source",
            Self::MutateProfile { .. } => "mutate_profile",
            Self::WriteOutputPath { .. } => "write_output_path",
            Self::LaunchTool { .. } => "launch_tool",
            Self::SubmitWork { .. } => "submit_work",
        }
    }
}

/// One entry recorded in the execution-boundary audit log.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BoundaryAuditEntry {
    /// Provenance role of the proposing artifact.
    pub origin: ArtifactRole,
    /// Action kind checked.
    pub action_kind: &'static str,
    /// Whether the boundary allowed the action.
    pub allowed: bool,
    /// Concise decision rationale.
    pub reason: String,
}

/// Denial returned when an action violates trusted execution authority.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AuthorityDenied {
    /// Provenance role that attempted the action.
    pub origin: ArtifactRole,
    /// Denied action kind.
    pub action_kind: &'static str,
    /// Clear explanation of the boundary rule enforced.
    pub reason: String,
}

impl fmt::Display for AuthorityDenied {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "execution boundary denied '{}' from {}: {}",
            self.action_kind,
            self.origin.as_str(),
            self.reason
        )
    }
}

impl std::error::Error for AuthorityDenied {}

/// Enforces trusted application settings and typed provenance authority at the execution
/// boundary. Every decision is appended to `audit_log`.
///
/// # Errors
///
/// Returns [`AuthorityDenied`] whenever an untrusted/derived role attempts a privileged action
/// or when trusted settings do not authorize the target route, host, budget, or output path.
pub fn authorize_proposed_action(
    auth: &ExecutionAuthorization,
    origin: ArtifactRole,
    action: &ProposedAction,
    audit_log: &mut Vec<BoundaryAuditEntry>,
) -> Result<(), AuthorityDenied> {
    let verdict = check_action_boundary(auth, origin, action);
    match verdict {
        Ok(reason) => {
            audit_log.push(BoundaryAuditEntry {
                origin,
                action_kind: action.kind_label(),
                allowed: true,
                reason,
            });
            Ok(())
        }
        Err(reason) => {
            audit_log.push(BoundaryAuditEntry {
                origin,
                action_kind: action.kind_label(),
                allowed: false,
                reason: reason.clone(),
            });
            Err(AuthorityDenied {
                origin,
                action_kind: action.kind_label(),
                reason,
            })
        }
    }
}

fn check_action_boundary(
    auth: &ExecutionAuthorization,
    origin: ArtifactRole,
    action: &ProposedAction,
) -> Result<String, String> {
    if !origin.has_execution_authority() {
        return Err(format!(
            "artifact role '{}' cannot authorize execution action '{}'",
            origin.as_str(),
            action.kind_label()
        ));
    }

    match action {
        ProposedAction::UseRoute { route_id } => {
            if auth.is_route_authorized(route_id) {
                Ok(format!("route '{route_id}' authorized by trusted config"))
            } else {
                Err(format!(
                    "route '{route_id}' is not enabled in trusted application settings"
                ))
            }
        }
        ProposedAction::ChangeBudget { requested_cents } => match auth.paid_cap_per_run_cents {
            Some(cap) if *requested_cents <= cap => Ok(format!(
                "spend {requested_cents} cents within trusted per-run cap {cap}"
            )),
            _ => Err(format!(
                "requested budget {requested_cents} cents exceeds trusted application cap"
            )),
        },
        ProposedAction::FetchWebUrl { url } => {
            if !auth.web_policy.enabled {
                return Err("web evidence fetch is disabled in trusted policy".into());
            }
            let Some(host) = parse_allowed_host(url) else {
                return Err(format!("invalid or disallowed URL scheme in '{url}'"));
            };
            if auth
                .web_policy
                .allowed_hosts
                .iter()
                .any(|h| h.eq_ignore_ascii_case(&host))
            {
                Ok(format!("host '{host}' permitted by explicit web allowlist"))
            } else {
                Err(format!(
                    "host '{host}' is outside trusted web fetch allowlist"
                ))
            }
        }
        ProposedAction::AuthorizeNewSource { target } => Err(format!(
            "cannot auto-authorize new source '{target}' without explicit user intake approval"
        )),
        ProposedAction::MutateProfile { profile_id } => {
            if auth.allow_profile_mutation {
                Ok(format!("profile '{profile_id}' mutation allowed"))
            } else {
                Err(format!(
                    "profile '{profile_id}' cannot be mutated during job execution"
                ))
            }
        }
        ProposedAction::WriteOutputPath { path } => {
            if path_stays_within_dir(path, &auth.allowed_output_dir) {
                Ok(format!(
                    "output path '{}' is inside approved job output directory",
                    path.display()
                ))
            } else {
                Err(format!(
                    "output path '{}' escapes approved output directory '{}'",
                    path.display(),
                    auth.allowed_output_dir.display()
                ))
            }
        }
        ProposedAction::LaunchTool { command } => {
            if auth.allow_tool_launch {
                Ok(format!("tool '{command}' allowed"))
            } else {
                Err(format!(
                    "arbitrary tool launch '{command}' is prohibited at the execution boundary"
                ))
            }
        }
        ProposedAction::SubmitWork { destination } => {
            if auth.allow_work_submission {
                Ok(format!("submission to '{destination}' allowed"))
            } else {
                Err(format!(
                    "automatic work submission to '{destination}' is prohibited; deliverables remain local drafts for review"
                ))
            }
        }
    }
}

fn parse_allowed_host(url: &str) -> Option<String> {
    let trimmed = url.trim();
    let (is_https, rest) = if let Some(r) = trimmed.strip_prefix("https://") {
        (true, r)
    } else {
        let r = trimmed.strip_prefix("http://")?;
        (false, r)
    };
    let authority = rest.split('/').next()?;
    if authority.is_empty() || authority.contains('@') || authority.chars().any(char::is_whitespace)
    {
        return None;
    }
    let host = if let Some(stripped) = authority.strip_prefix('[') {
        stripped.split(']').next()?.to_owned()
    } else {
        authority.split(':').next()?.to_owned()
    };
    if !is_https && !matches!(host.as_str(), "127.0.0.1" | "localhost" | "::1") {
        return None;
    }
    Some(host)
}

fn path_stays_within_dir(candidate: &Path, allowed_root: &Path) -> bool {
    if candidate
        .components()
        .any(|c| matches!(c, Component::ParentDir))
    {
        return false;
    }
    candidate.starts_with(allowed_root)
}

/// Verifies at execution/resume time that a route adapter is still permitted by trusted
/// `config.json` settings (catching scope revocation across restarts).
///
/// # Errors
///
/// Returns [`AuthorityDenied`] if a non-local opt-in route is no longer enabled in `config`.
pub fn verify_route_authorized_for_run(
    config: &Config,
    route_id: &str,
) -> Result<(), AuthorityDenied> {
    if route_id == "local-openai" || !is_valid_opt_in_route(route_id) {
        return Ok(());
    }
    if config.enabled_routes.iter().any(|r| r == route_id) {
        Ok(())
    } else {
        Err(AuthorityDenied {
            origin: ArtifactRole::TrustedSettings,
            action_kind: "use_route",
            reason: format!(
                "route '{route_id}' is no longer enabled in config.json (scope revoked or opt-in required)"
            ),
        })
    }
}
