<#
.SYNOPSIS
  What there is on this PC, before Daedalus and after it went. It only reads.

.DESCRIPTION
  In an administrator PowerShell:

    agent\before-after.ps1 look before      on the PC without Daedalus
      install, open the window, join a home, start Claude once
    daedalus-agent uninstall everything --sure
      wait five seconds: Windows removes the running program after it ended
    agent\before-after.ps1 look after
    agent\before-after.ps1 compare before after

  The lists hold the names of your files: they stay in
  C:\Windows\Temp\before-after, and are yours to remove. After "keep-data" the
  same, and what `compare` shows is what was kept.
#>
param([string]$Do, [string]$One, [string]$Two)

$all = Join-Path $env:SystemRoot 'Temp\before-after'
$kinds = 'files', 'registry', 'services', 'tasks', 'accounts', 'programs', 'firewall', 'network', 'hosts'

function Look([string]$Name) {
  $out = Join-Path $all $Name
  New-Item -ItemType Directory -Force $out | Out-Null
  function Save([string]$Kind, $Lines) {
    @($Lines | ForEach-Object { "$_" } | Sort-Object -Unique) | Set-Content -Encoding UTF8 (Join-Path $out $Kind)
  }
  # Links are listed and never followed (PowerShell 5 follows them with -Recurse).
  $files = New-Object System.Collections.Generic.List[string]
  $todo = New-Object System.Collections.Generic.Stack[string]
  foreach ($top in $env:ProgramFiles, ${env:ProgramFiles(x86)}, $env:ProgramData, (Join-Path $env:SystemDrive 'Users')) {
    if ($top) { $todo.Push($top) }
  }
  while ($todo.Count) {
    foreach ($item in Get-ChildItem -LiteralPath $todo.Pop() -Force -ErrorAction SilentlyContinue) {
      $files.Add($item.FullName)
      if ($item.PSIsContainer -and -not ($item.Attributes -band [IO.FileAttributes]::ReparsePoint)) { $todo.Push($item.FullName) }
    }
  }
  Save files $files
  $keys = 'HKLM:\SOFTWARE\Microsoft\Windows\CurrentVersion\Run', 'HKCU:\SOFTWARE\Microsoft\Windows\CurrentVersion\Run'
  $values = foreach ($k in $keys) {
    $key = Get-Item $k -ErrorAction SilentlyContinue
    if ($key) { foreach ($v in $key.GetValueNames()) { "$k $v = $($key.GetValue($v))" } }
  }
  $apps = Get-ChildItem 'HKLM:\SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall', 'HKLM:\SOFTWARE', 'HKCU:\SOFTWARE' -ErrorAction SilentlyContinue | ForEach-Object Name
  Save registry (@($values) + @($apps))
  Save services (Get-CimInstance Win32_Service | ForEach-Object { "$($_.Name) $($_.StartMode) $($_.PathName)" })
  Save tasks (Get-ScheduledTask | ForEach-Object { "$($_.TaskPath)$($_.TaskName)" })
  Save accounts (Get-LocalUser | ForEach-Object Name)
  Save programs (Get-Process | ForEach-Object { "$($_.ProcessName) $($_.Path)" })
  Save firewall (Get-NetFirewallRule | ForEach-Object { "$($_.Name) $($_.DisplayName) $($_.Enabled) $($_.Action)" })
  Save network (@(Get-NetAdapter -IncludeHidden | ForEach-Object Name) + @(Get-NetTCPConnection -State Listen | ForEach-Object { "$($_.LocalAddress):$($_.LocalPort)" }))
  Copy-Item (Join-Path $env:SystemRoot 'System32\drivers\etc\hosts') (Join-Path $out 'hosts')
  "$($files.Count) files listed"
}

function Compare-Looks([string]$A, [string]$B) {
  foreach ($kind in $kinds) {
    $was = @(Get-Content (Join-Path $all "$A\$kind"))
    $now = @(Get-Content (Join-Path $all "$B\$kind"))
    $changed = @(Compare-Object $was $now)
    if (-not $changed) { "${kind}: the same"; continue }
    "${kind}:"
    $changed | Where-Object InputObject -match 'daedalus' | ForEach-Object { "  OURS  $($_.SideIndicator) $($_.InputObject)" }
    $changed | Where-Object InputObject -notmatch 'daedalus' | Select-Object -First 200 | ForEach-Object { "  other $($_.SideIndicator) $($_.InputObject)" }
  }
  'Nothing may say OURS after "everything". Read the others: programs you used in between write files too.'
}

switch ($Do) {
  'look' { if ($One) { Look $One } }
  'compare' { if ($Two) { Compare-Looks $One $Two } }
  default { Get-Help $PSCommandPath }
}
