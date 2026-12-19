"""Build a systemd EnvironmentFile from the committed, public vault policy."""
import json
import re
import sys
from pathlib import Path

import yaml


class Policy(yaml.SafeLoader):
    def construct_mapping(self, node, deep=False):
        # Duplicate keys and YAML merges could change the winning rule.
        if any(key.tag == "tag:yaml.org,2002:merge" for key, _ in node.value):
            raise ValueError()
        result = super().construct_mapping(node, deep)
        if len(result) != len(node.value):
            raise ValueError()
        return result


def recipients(path):
    policy = yaml.load(path.read_text(), Loader=Policy)
    # Match the site vault's rule, not the host's top-level SOPS policy.
    # Trust only the aliases selected by that rule, not all declared keys.
    (rule,) = policy["creation_rules"]
    if set(rule) != {"path_regex", "key_groups"} or rule["path_regex"] != (
        r"^vault/(apps/)?[a-z0-9-]+\.sops$"
    ):
        raise ValueError()
    (group,) = rule["key_groups"]
    if set(group) != {"age"}:
        raise ValueError()
    selected = group["age"]
    # Hybrid age recipients start with age1pq1. The second separator
    # belongs to the prefix and is never accepted inside the payload.
    if not isinstance(selected, list) or not selected or not all(
        isinstance(key, str) and re.fullmatch(r"age1(?:pq1)?[023456789acdefghjklmnpqrstuvwxyz]+", key)
        for key in selected
    ):
        raise ValueError()
    if len(set(selected)) != len(selected):
        raise ValueError()
    return json.dumps(selected, separators=(",", ":"))


if __name__ == "__main__":
    try:
        value = recipients(Path(sys.argv[1]))
    except Exception:
        # YAML errors can include source lines. Never echo the policy.
        sys.exit("Cannot establish unique public age recipients for the apps vault.")
    Path(sys.argv[2]).write_text(f"DAEDALUS_DEPLOY_AGE_RECIPIENTS='{value}'\n")
