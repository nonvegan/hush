# Installs Hush for you, or updates it, and starts it. No administrator rights needed.
# Right-click this file and choose "Run with PowerShell". It can be kept anywhere.
#
# The first time it also lets Hush start together with Windows, as an icon next to the clock.
# To change that later, use the settings of Hush.

$ErrorActionPreference = 'Stop'
$new = $null
try {
    # The newest one of: next to this file, in "dist" next to it, and in ~/Projects/hush/dist inside WSL.
    $places = @((Join-Path $PSScriptRoot 'hush.exe'), (Join-Path $PSScriptRoot 'dist\hush.exe'))
    if (Get-Command wsl.exe -ErrorAction SilentlyContinue) {
        # wsl.exe puts empty characters between the letters of its answer.
        $places += (wsl.exe -l -q) -replace "`0" | Where-Object { $_.Trim() } |
            ForEach-Object { Get-ChildItem -LiteralPath "\\wsl.localhost\$($_.Trim())\home" -Directory -ErrorAction SilentlyContinue } |
            ForEach-Object { Join-Path $_.FullName 'Projects\hush\dist\hush.exe' }
    }
    $from = $places | Where-Object { Test-Path -LiteralPath $_ -ErrorAction SilentlyContinue } |
        Sort-Object { (Get-Item -LiteralPath $_).LastWriteTime } -Descending |
        Select-Object -First 1
    if (-not $from) { throw 'hush.exe was not found. Build it first, or put it next to this file.' }

    $folder = Join-Path $env:LOCALAPPDATA 'Programs\Hush'
    $to = Join-Path $folder 'Hush.exe'
    $first = -not (Test-Path -LiteralPath $to)
    [void](New-Item -ItemType Directory -Path $folder -Force)
    $new = Join-Path $folder 'Hush.new.exe'
    Copy-Item -LiteralPath $from -Destination $new -Force

    # Windows does not replace a program while it runs. The new one asks the old one to quit.
    # The first versions don't understand that, but they quit when their window closes.
    if (Get-Process -Name hush -ErrorAction SilentlyContinue) {
        Start-Process -FilePath $new -ArgumentList '--quit' -Wait
        $old = @(Get-Process -Name hush -ErrorAction SilentlyContinue)
        if ($old) {
            $old | ForEach-Object { [void]$_.CloseMainWindow() }
            $old | Wait-Process -Timeout 5 -ErrorAction SilentlyContinue
            $old | Where-Object { -not $_.HasExited } | Stop-Process -Force
        }
        Start-Sleep -Milliseconds 300
    }
    Move-Item -LiteralPath $new -Destination $to -Force

    # Shortcuts in the Start menu and on the desktop.
    $desktop = [Environment]::GetFolderPath('Desktop')
    $shell = New-Object -ComObject WScript.Shell
    foreach ($place in [Environment]::GetFolderPath('Programs'), $desktop) {
        $link = $shell.CreateShortcut((Join-Path $place 'Hush.lnk'))
        $link.TargetPath = $to
        $link.WorkingDirectory = $folder
        $link.Description = 'Hush'
        $link.Save()
    }

    # The old update script put the program itself on the desktop. The shortcut replaces it.
    $copy = Join-Path $desktop 'Hush.exe'
    if ((Test-Path -LiteralPath $copy) -and (Get-Item -LiteralPath $copy).VersionInfo.ProductName -eq 'Hush') {
        Remove-Item -LiteralPath $copy -Force
    }

    if ($first) {
        Set-ItemProperty -Path 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Run' -Name 'Hush' -Value "`"$to`" --background"
    }
    # Without this, Windows can go on showing the icon of an older version.
    Start-Process -FilePath 'ie4uinit.exe' -ArgumentList '-show' -ErrorAction SilentlyContinue
    Start-Process -FilePath $to
}
catch {
    Write-Host "Hush was not installed: $_" -ForegroundColor Red
    if ($new) { Remove-Item -LiteralPath $new -Force -ErrorAction SilentlyContinue }
    [void](Read-Host 'Press Enter to close')
}
