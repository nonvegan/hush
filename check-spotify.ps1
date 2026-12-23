# Finds out why Soloist can't reach Spotify. It only looks and changes nothing.
# Right-click this file and choose "Run with PowerShell".
# The result is shown and copied, so that it can be pasted. It holds no key, name or address.

$report = New-Object System.Collections.Generic.List[string]
function Say([string]$words, [string]$color = 'Gray') {
    $report.Add($words)
    Write-Host $words -ForegroundColor $color
}

# 0 is success. The others are curl's own numbers.
$meaning = @{ 0 = 'works'; 5 = 'proxy not found'; 6 = 'name not found'; 7 = 'no connection'; 28 = 'no answer in time'; 35 = 'secure connection failed'; 60 = 'certificate not trusted' }
function Test-Server([string]$server, [int]$version) {
    $answer = & curl.exe "-$version" -s -m 8 -o NUL -w '%{time_total}' "https://$server/"
    $code = $LASTEXITCODE
    $words = $meaning[$code]
    if (-not $words) { $words = "curl error $code" }
    Say ('  {0,-24} IPv{1}  {2} ({3} s)' -f $server, $version, $words, $answer)
    return $code
}

Say 'Connections to Spotify:'
$four = @(); $six = @()
foreach ($server in 'login5.spotify.com', 'clienttoken.spotify.com', 'accounts.spotify.com', 'apresolve.spotify.com') {
    $four += Test-Server $server 4
    $six += Test-Server $server 6
}

$exe = $null
$running = Get-Process -Name soloist -ErrorAction SilentlyContinue | Select-Object -First 1
if ($running) { $exe = $running.Path }
if (-not $exe) {
    $exe = Get-ChildItem "$env:LOCALAPPDATA\Programs\Soloist" -Filter soloist.exe -Recurse -ErrorAction SilentlyContinue |
        Select-Object -First 1 -ExpandProperty FullName
}
Say "Soloist found: $([bool]$exe), running: $([bool]$running)"

$blocks = @()
if ($exe) {
    Write-Host 'Looking through the firewall rules. This can take a moment...'
    $blocks = @(Get-NetFirewallApplicationFilter -ErrorAction SilentlyContinue | Where-Object { $_.Program -eq $exe } |
        Get-NetFirewallRule -ErrorAction SilentlyContinue |
        Where-Object { $_.Direction -eq 'Outbound' -and $_.Action -eq 'Block' -and $_.Enabled -eq 'True' })
}
Say "Windows Firewall rules that stop Soloist from connecting out: $($blocks.Count)"
$closed = @(Get-NetFirewallProfile -ErrorAction SilentlyContinue | Where-Object { $_.DefaultOutboundAction -eq 'Block' })
Say "Firewall profiles that block everything by default: $($closed.Count)"

$guards = @()
foreach ($kind in 'AntiVirusProduct', 'FirewallProduct') {
    $guards += Get-CimInstance -Namespace root/SecurityCenter2 -ClassName $kind -ErrorAction SilentlyContinue |
        Select-Object -ExpandProperty displayName
}
$guards = @($guards | Sort-Object -Unique)
Say "Security programs: $($guards -join ', ')"

$adapters = @(Get-NetAdapter -ErrorAction SilentlyContinue | Where-Object { $_.Status -eq 'Up' } |
    Select-Object -ExpandProperty InterfaceDescription)
Say "Network adapters: $($adapters -join ', ')"

$settings = Get-ItemProperty 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Internet Settings' -ErrorAction SilentlyContinue
$proxy = ($settings.ProxyEnable -eq 1) -or [bool]$settings.AutoConfigURL -or [bool]$env:HTTPS_PROXY -or [bool]$env:ALL_PROXY
Say "Proxy set: $proxy"
$lines = @(Get-Content "$env:WINDIR\System32\drivers\etc\hosts" -ErrorAction SilentlyContinue |
    Where-Object { $_ -match 'spotify' -and $_ -notmatch '^\s*#' })
Say "Lines about Spotify in the hosts file: $($lines.Count)"

Say ''
$others = @($guards | Where-Object { $_ -notmatch 'Defender' })
if ($lines.Count) {
    Say 'Likely cause: the hosts file sends Spotify somewhere else. An ad blocker for Spotify may have done that.' 'Yellow'
}
elseif ($blocks.Count -or $closed.Count) {
    Say 'Likely cause: Windows Firewall stops Soloist from connecting out.' 'Yellow'
}
elseif (@($four | Where-Object { $_ -ne 0 }).Count) {
    Say 'Likely cause: this computer cannot reach some of Spotify''s servers. A VPN, proxy or ad blocker can do that.' 'Yellow'
}
elseif ($six -contains 28 -or $six -contains 35) {
    Say 'Likely cause: IPv6 is on but does not work here, and Soloist may be waiting for it.' 'Yellow'
}
elseif ($others.Count) {
    Say "Spotify can be reached, but not by Soloist. $($others -join ' or ') may be blocking soloist.exe." 'Yellow'
}
else {
    Say 'Nothing stands out. Spotify can be reached from this computer.' 'Yellow'
}

$report -join "`r`n" | Set-Clipboard
Write-Host ''
Write-Host 'Copied, ready to paste.' -ForegroundColor Green
[void](Read-Host 'Press Enter to close')
