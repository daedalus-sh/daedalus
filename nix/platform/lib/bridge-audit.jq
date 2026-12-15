# Pre-switch permits new bridges and planned membership changes. A bridge
# that exists with incompatible settings cannot be fixed by create --ignore.
def names: [.containers[]?.name] | sort;
def check($name; $spec; $live):
  if $live == null then
    if $pre then empty else {bridge:$name, problem:"missing"} end
  else
    ($live | names) as $members |
    (if $live.driver != "bridge" or $live.internal != $spec.internal
      or $live.dns_enabled != true
      or ($spec.subnet != null and ([$live.subnets[].subnet] != [$spec.subnet]))
     then {bridge:$name, problem:"settings", expected:$spec,
           actual:($live | {driver,internal,dns_enabled,subnets})} else empty end),
    (if ($pre|not) and $members != $spec.members then
      {bridge:$name, problem:"membership", missing:($spec.members - $members),
       unexpected:($members - $spec.members)} else empty end)
  end;
INDEX(.[]; .name) as $actual |
$desired[0] as $want |
{problems: [$want | to_entries[] | check(.key; .value; $actual[.key])],
 unmanaged: [$actual | to_entries[] | select(.key != "podman" and ($want[.key] == null))
   | {bridge:.key, members:(.value|names)}]}
