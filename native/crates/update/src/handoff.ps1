$ErrorActionPreference = 'Stop'
$parent = [Diagnostics.Process]::GetProcessById([int]$env:NOTEBOARD_UPDATE_PARENT_PID)
# Acquire the process handle before returning READY. It identifies the exact
# old process, even if Windows reuses its PID after exit.
$null = $parent.Handle
$session = $parent.SessionId
$directory = [IO.Path]::GetDirectoryName($env:NOTEBOARD_UPDATE_PARENT_EXE)

# The current-user Tauri NSIS installer writes this value on install.
$key = [Microsoft.Win32.Registry]::CurrentUser.OpenSubKey('Software\crazyfigure\NoteBoard')
$registered = if ($key) { $key.GetValue('') }
if (!$registered -or
    ![IO.Path]::GetFullPath($registered).TrimEnd('\').Equals($directory.TrimEnd('\'), [StringComparison]::OrdinalIgnoreCase) -or
    ![IO.File]::Exists([IO.Path]::Combine($directory, 'uninstall.exe'))) {
    [Console]::Out.WriteLine('NOT_INSTALLED')
    exit 1
}
$key.Dispose()

# The app keeps its verified handle open until this read lease is acquired.
$lease = [IO.File]::Open($env:NOTEBOARD_UPDATE_INSTALLER, [IO.FileMode]::Open, [IO.FileAccess]::Read, [IO.FileShare]::Read)
$restartRequested = $env:NOTEBOARD_UPDATE_RESTART -eq '1'
$started = $null
try {
    [Console]::Out.WriteLine('READY')
    [Console]::Out.Flush()
    $parent.WaitForExit()
    if ($parent.ExitCode -ne [int]$env:NOTEBOARD_UPDATE_EXIT_CODE) { exit 0 }

    $installer = [Diagnostics.ProcessStartInfo]::new()
    $installer.FileName = $env:NOTEBOARD_UPDATE_INSTALLER
    $installer.WorkingDirectory = $directory
    # Keep the user's current desktop and Start menu shortcut choices.
    $installer.Arguments = '/S /UPDATE /NS'
    if ($restartRequested) { $installer.Arguments += ' /R' }
    # NSIS consumes /D= through the end of the raw command line, including spaces.
    $installer.Arguments += ' /D=' + $directory
    $installer.UseShellExecute = $false
    $installer.CreateNoWindow = $true
    try {
        $started = [Diagnostics.Process]::Start($installer)
    } catch {
        # A start failure is handled like an unsuccessful installation below.
    }
} finally {
    $lease.Dispose()
    $parent.Dispose()
}

if ($started) {
    try {
        $started.WaitForExit()
        if ($started.ExitCode -eq 0) { exit 0 }
    } finally {
        $started.Dispose()
    }
}

if ($restartRequested -and [IO.File]::Exists($env:NOTEBOARD_UPDATE_PARENT_EXE)) {
    $name = [IO.Path]::GetFileNameWithoutExtension($env:NOTEBOARD_UPDATE_PARENT_EXE)
    $running = [Diagnostics.Process]::GetProcessesByName($name)
    try {
        foreach ($process in $running) {
            if (!$process.HasExited -and $process.SessionId -eq $session) { exit 1 }
        }
    } finally {
        foreach ($process in $running) { $process.Dispose() }
    }
    $app = [Diagnostics.ProcessStartInfo]::new($env:NOTEBOARD_UPDATE_PARENT_EXE)
    $app.WorkingDirectory = $directory
    $app.UseShellExecute = $false
    [Diagnostics.Process]::Start($app).Dispose()
}
exit 1
