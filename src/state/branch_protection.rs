//! Branch protection rules of a repository.

use jiff::Timestamp;
use serde::Deserialize;

/// The settings of one rule, as a fixture states them. Whitelists name users and teams
/// directly; the fake models no memberships to resolve them against.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct BranchProtectionSeed {
    /// A branch name, or a glob over branch names.
    pub rule_name: String,
    /// Whether pushes are allowed.
    pub enable_push: bool,
    /// Whether pushes are limited to a whitelist.
    pub enable_push_whitelist: bool,
    /// Users on the push whitelist.
    pub push_whitelist_usernames: Vec<String>,
    /// Teams on the push whitelist.
    pub push_whitelist_teams: Vec<String>,
    /// Whether deploy keys may push.
    pub push_whitelist_deploy_keys: bool,
    /// Whether merging is limited to a whitelist.
    pub enable_merge_whitelist: bool,
    /// Users on the merge whitelist.
    pub merge_whitelist_usernames: Vec<String>,
    /// Teams on the merge whitelist.
    pub merge_whitelist_teams: Vec<String>,
    /// Whether merging needs passing status checks.
    pub enable_status_check: bool,
    /// The status contexts that have to pass.
    pub status_check_contexts: Vec<String>,
    /// How many approvals a pull request needs.
    pub required_approvals: i64,
    /// Whether only whitelisted reviewers' approvals count.
    pub enable_approvals_whitelist: bool,
    /// Users whose approvals count.
    pub approvals_whitelist_username: Vec<String>,
    /// Teams whose approvals count.
    pub approvals_whitelist_teams: Vec<String>,
    /// Whether rejected reviews block merging.
    pub block_on_rejected_reviews: bool,
    /// Whether official review requests block merging.
    pub block_on_official_review_requests: bool,
    /// Whether an outdated branch blocks merging.
    pub block_on_outdated_branch: bool,
    /// Whether new commits dismiss approvals.
    pub dismiss_stale_approvals: bool,
    /// Whether approvals of outdated commits are ignored.
    pub ignore_stale_approvals: bool,
    /// Whether commits have to be signed.
    pub require_signed_commits: bool,
    /// Glob of files that only whitelisted users may change.
    pub protected_file_patterns: String,
    /// Glob of files that stay editable.
    pub unprotected_file_patterns: String,
    /// Whether administrators are bound by the rule.
    pub apply_to_admins: bool,
}

/// A rule and when it was created.
#[derive(Clone, Debug)]
pub struct BranchProtection {
    /// The rule's settings.
    pub rule: BranchProtectionSeed,
    /// When the rule was created.
    pub created: Timestamp,
}

impl BranchProtection {
    /// Whether the rule name is a branch name, not a glob, as Forgejo tells them apart: any of
    /// the characters of its glob syntax makes it a pattern.
    pub fn is_plain(&self) -> bool {
        !self
            .rule
            .rule_name
            .contains(['*', '?', '\\', '[', ']', '{', '}'])
    }
}

/// The rules in the order Forgejo lists them: plain names before globs, then oldest first.
pub fn listed(rules: &[BranchProtection]) -> Vec<&BranchProtection> {
    let mut listed: Vec<_> = rules.iter().collect();
    listed.sort_by_key(|rule| (!rule.is_plain(), rule.created));
    listed
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rule(name: &str, created: i64) -> BranchProtection {
        BranchProtection {
            rule: BranchProtectionSeed {
                rule_name: name.to_owned(),
                ..Default::default()
            },
            created: Timestamp::from_second(created).unwrap(),
        }
    }

    #[test]
    fn plain_names_are_listed_before_globs_and_each_group_oldest_first() {
        let rules = [
            rule("release/*", 1),
            rule("main", 3),
            rule("dev", 2),
            rule("v?", 0),
        ];
        let names: Vec<_> = listed(&rules)
            .iter()
            .map(|rule| rule.rule.rule_name.as_str())
            .collect();
        assert_eq!(names, ["dev", "main", "v?", "release/*"]);
    }
}
