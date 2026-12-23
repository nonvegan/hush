# Turns off IPv6 on the network adapter that uses it, because it doesn't work on this network
# and Soloist waits for it. Everything keeps working over IPv4.
# Right-click this file and choose "Run with PowerShell". Run it again to turn IPv6 back on.

$ErrorActionPreference = 'Stop'

# Only an administrator may change network adapters, so this asks Windows for permission.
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

# 0 means that Spotify's sign-in server answered.
function Test-Spotify([int]$version) {
    & curl.exe "-$version" -s -m 6 -o NUL 'https://login5.spotify.com/' | Out-Null
    return $LASTEXITCODE
}

try {
    $real = @(Get-NetAdapter -Physical | Where-Object { $_.Status -eq 'Up' } | Select-Object -ExpandProperty Name)
    if (-not $real) { throw 'No connected network adapter was found.' }
    $bindings = @(Get-NetAdapterBinding -Name $real -ComponentID ms_tcpip6)
    $on = @($bindings | Where-Object { $_.Enabled })
    $off = @($bindings | Where-Object { -not $_.Enabled })

    if ($on) {
        if ((Test-Spotify 6) -eq 0) {
            Write-Host 'IPv6 works now, so nothing was changed.' -ForegroundColor Green
        }
        else {
            foreach ($adapter in $on) {
                Disable-NetAdapterBinding -Name $adapter.Name -ComponentID ms_tcpip6
                Write-Host "IPv6 is now off on: $($adapter.Name)"
            }
            Start-Sleep -Seconds 3
            if ((Test-Spotify 4) -eq 0) {
                Write-Host 'Spotify answers. Now click "Try again" in the settings of Hush.' -ForegroundColor Green
            }
            else {
                Write-Host 'Spotify does not answer yet. Wait a moment. If it stays that way, run this again to undo it.' -ForegroundColor Yellow
            }
        }
    }
    else {
        Write-Host "IPv6 is off on: $(($off | Select-Object -ExpandProperty Name) -join ', ')"
        if ((Read-Host 'Turn it back on? (y/n)') -eq 'y') {
            foreach ($adapter in $off) { Enable-NetAdapterBinding -Name $adapter.Name -ComponentID ms_tcpip6 }
            Write-Host 'IPv6 is on again.' -ForegroundColor Green
        }
    }
}
catch {
    Write-Host "Something went wrong: $_" -ForegroundColor Red
}
[void](Read-Host 'Press Enter to close')
