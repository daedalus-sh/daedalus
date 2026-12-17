//! Git-backed Apply. A backend builds the expected tree in an isolated
//! index from the approved base and exact files. Never learn the expected
//! candidate from the shared staging area, even while holding the lease.
use super::Check;

#[derive(Clone, Copy)]
pub struct Base<'a> {
    pub branch: &'a str,
    pub head: &'a str,
    pub tree: &'a str,
}

#[derive(Clone, Copy)]
pub enum Expected<'a> {
    Clean,
    Staged {
        candidate: &'a str,
    },
    /// The commit may have completed before the worker lost its receipt.
    /// Pin its ID for subsequent steps once reconciled.
    Committed {
        candidate: &'a str,
        operation: &'a str,
        receipt: Option<&'a str>,
    },
}

/// Read under the writer lease. An adapter must refuse failed probes,
/// including an unreadable index, instead of substituting empty output.
#[derive(Clone, Copy)]
pub struct Observation<'a> {
    /// Full symbolic HEAD. Detached or unreadable is never a match.
    pub branch: Option<&'a str>,
    pub head: &'a str,
    pub head_tree: &'a str,
    pub parents: &'a [&'a str],
    /// Exactly one operation marker, parsed from the expected commit.
    pub operation: Option<&'a str>,
    pub index_tree: &'a str,
    pub unstaged: bool,
    pub untracked: bool,
    pub generation: &'a str,
}

pub(super) fn oid(s: &str) -> bool {
    matches!(s.len(), 40 | 64)
        && s.bytes()
            .all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase())
        && s.bytes().any(|c| c != b'0')
}

/// Compare the independently rendered tree only after validating the
/// checkout. A separately committed app secret can still need activation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Candidate {
    Changed,
    Unchanged,
    RebuildExisting,
}

impl Base<'_> {
    /// Shadow classification only. Never grants permission to start work.
    /// None for the vault comparison means the running revision is unknown.
    pub fn classify(self, candidate: &str, vault_matches: Option<bool>) -> Option<Candidate> {
        if !oid(self.tree) || !oid(candidate) || candidate.len() != self.tree.len() {
            return None;
        }
        Some(if self.tree != candidate {
            Candidate::Changed
        } else if vault_matches == Some(true) {
            Candidate::Unchanged
        } else {
            Candidate::RebuildExisting
        })
    }

    /// Narrow an existing check. This never grants authorization, obtains
    /// a lease, or clears a failed backend or ownership check.
    pub fn check(
        self,
        mut check: Check,
        expected: Expected<'_>,
        generation: &str,
        seen: Observation<'_>,
    ) -> Check {
        let valid = |s: &str| oid(s) && s.len() == self.head.len();
        let base = seen.head == self.head && seen.head_tree == self.tree;
        check.matches &= self
            .branch
            .strip_prefix("refs/heads/")
            .is_some_and(|name| !name.is_empty())
            && seen.branch == Some(self.branch)
            && valid(self.head)
            && valid(self.tree)
            && valid(seen.index_tree)
            && !generation.is_empty()
            && generation == seen.generation
            && !seen.unstaged
            && !seen.untracked
            && match expected {
                Expected::Clean => base && seen.index_tree == self.tree,
                Expected::Staged { candidate } => base && seen.index_tree == candidate,
                Expected::Committed {
                    candidate,
                    operation,
                    receipt,
                } => {
                    valid(seen.head)
                        && seen.head != self.head
                        && seen.parents == [self.head]
                        && !operation.trim().is_empty()
                        && seen.operation == Some(operation)
                        && receipt.is_none_or(|rev| rev == seen.head)
                        && seen.head_tree == candidate
                        && seen.index_tree == candidate
                }
            };
        check
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::apply::Requirement;
    #[test]
    fn commit_requires_one_matching_parent_operation_and_tree() {
        let head = "a".repeat(40);
        let tree = "b".repeat(40);
        let rev = "c".repeat(40);
        let candidate = "d".repeat(40);
        let base = Base {
            branch: "refs/heads/main",
            head: &head,
            tree: &tree,
        };
        let seen = Observation {
            branch: Some(base.branch),
            head: &rev,
            head_tree: &candidate,
            parents: &[&head],
            operation: Some("one"),
            index_tree: &candidate,
            unstaged: false,
            untracked: false,
            generation: "old",
        };
        let check = Check {
            digest: [1; 32],
            authorized: false,
            writer: false,
            matches: true,
            requirement: Requirement::Satisfied,
        };
        let committed = |receipt| Expected::Committed {
            candidate: &candidate,
            operation: "one",
            receipt,
        };
        let verify = |s| base.check(check, committed(None), "old", s);
        assert!(verify(seen).matches);
        assert!(!verify(seen).authorized && !verify(seen).writer);
        assert!(
            base.check(check, committed(Some(&rev)), "old", seen)
                .matches
        );
        assert!(
            !base
                .check(check, committed(Some(&tree)), "old", seen)
                .matches
        );
        assert!(
            !base
                .check(
                    Check {
                        matches: false,
                        ..check
                    },
                    committed(None),
                    "old",
                    seen
                )
                .matches
        );
        for bad in [
            Observation {
                parents: &[&head, &rev],
                ..seen
            },
            Observation {
                parents: &[],
                ..seen
            },
            Observation {
                parents: &[&tree],
                ..seen
            },
            Observation {
                operation: None,
                ..seen
            },
            Observation {
                operation: Some("two"),
                ..seen
            },
            Observation {
                index_tree: &tree,
                ..seen
            },
            Observation {
                head_tree: &tree,
                ..seen
            },
            Observation {
                unstaged: true,
                ..seen
            },
            Observation {
                untracked: true,
                ..seen
            },
            Observation {
                generation: "new",
                ..seen
            },
            Observation {
                head: "abc",
                ..seen
            },
            Observation {
                head: &head,
                ..seen
            },
        ] {
            assert!(!verify(bad).matches);
        }
    }
}
