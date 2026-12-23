# Lets phones and speakers on your own network find Hush.
# Open Hush first, then right-click this file and choose "Run with PowerShell".
#
# It removes firewall rules that block incoming connections to Soloist, and adds one that
# allows them from your local network only, while Windows treats that network as private.
# To undo it: Remove-NetFirewallRule -DisplayName 'Soloist (Hush)'

$ErrorActionPreference = 'Stop'

# Only an administrator may change the firewall, so this asks Windows for permission.
$me = [Security.Principal.WindowsPrincipal][Security.Principal.WindowsIdentity]::GetCurrent()
if (-not $me.IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)) {
    try {
        Start-Process powershell.exe -Verb RunAs -ArgumentList "-NoProfile -ExecutionPolicy Bypass -File `"$PSCommandPath`""
    }
    catch {
        Write-Host "Nothing was changed: $_" -ForegroundColor Red
        [void](Read-Host 'Press Enter to close')
    }
    exit
}

try {
    $exe = (Get-Process -Name soloist -ErrorAction SilentlyContinue | Select-Object -First 1).Path
    if (-not $exe) { throw 'Soloist is not running. Open Hush, turn on "Play on this computer" and try again.' }
    Write-Host "Soloist: $exe"
    Write-Host 'Looking through the firewall rules. This can take a moment...'

    $blocks = @(Get-NetFirewallApplicationFilter | Where-Object { $_.Program -eq $exe } | Get-NetFirewallRule |
        Where-Object { $_.Direction -eq 'Inbound' -and $_.Action -eq 'Block' })
    if ($blocks) { $blocks | Remove-NetFirewallRule }
    Write-Host "Blocking rules removed: $($blocks.Count)"

    Get-NetFirewallRule -DisplayName 'Soloist (Hush)' -ErrorAction SilentlyContinue | Remove-NetFirewallRule
    New-NetFirewallRule -DisplayName 'Soloist (Hush)' -Direction Inbound -Program $exe -Action Allow `
        -Profile Private -RemoteAddress LocalSubnet | Out-Null
    Write-Host 'Soloist is now allowed on private networks.' -ForegroundColor Green

    foreach ($network in Get-NetConnectionProfile) {
        Write-Host "Network: $($network.Name) is $($network.NetworkCategory)"
        if ($network.NetworkCategory -eq 'Public') {
            Write-Host '  If this is your home network, set it to Private in Settings > Network & internet.' -ForegroundColor Yellow
        }
    }
}
catch {
    Write-Host "Something went wrong: $_" -ForegroundColor Red
}
[void](Read-Host 'Press Enter to close')
