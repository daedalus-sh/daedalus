//! Git-backed Apply. A backend builds the expected tree in an isolated
//! index from the approved base and exact files. Never learn the expected
//! candidate from the shared staging area, even while holding the lease.
use super::Check;

#[derive(Clone, Copy)]
pub struct Base<'a> {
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

impl Base<'_> {
    /// Narrow an existing check. This never grants authorization, obtains
    /// a lease, or clears a failed backend or ownership check.
    pub fn check(
        self,
        mut check: Check,
        expected: Expected<'_>,
        generation: &str,
        seen: Observation<'_>,
    ) -> Check {
        let valid = |s: &str| {
            matches!(s.len(), 40 | 64)
                && s.len() == self.head.len()
                && s.bytes()
                    .all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase())
                && s.bytes().any(|c| c != b'0')
        };
        let base = seen.head == self.head && seen.head_tree == self.tree;
        check.matches &= valid(self.head)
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
            head: &head,
            tree: &tree,
        };
        let seen = Observation {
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
