# Kalino on Windows in one line, its compiled programs, with no administrator:
#     powershell -ExecutionPolicy ByPass -c "irm <this file's raw address> | iex"
# It finds the newest Windows package in the release's SHA256SUMS (its tar.xz, which Windows' own tar unpacks, or its zip
# where that tar has no xz), downloads it, checks it against its SHA-256, unpacks
# it into the versions folder, %LOCALAPPDATA%\Kalino\versions\<version>\ by default, and puts that version's folder
# on the user's PATH in place of an earlier version's. Run it again to update, or to mend an install that lost a file.
# Once the new version is in place, the versions an installer put there before go, each the files its record lists:
# those in the versions folder and those an earlier installer put beside Kalino's files (%LOCALAPPDATA%\Kalino\
# <version>\); one still running stays, and goes as the new one starts (kalino asks so: KALINO_TIDY). Kalino's
# settings, keys and records are kalino's to keep, in its own folder (%LOCALAPPDATA%\Kalino, or the one KALINO_HOME
# names): nothing here writes or moves them. The programs into a folder of one's own, kept in the user's
# KALINO_INSTALL_DIR for every later run of this (the default named again takes the variable away):
#     $env:KALINO_INSTALL_DIR='D:\Kalino'; irm https://heykalino.com/install.ps1 | iex
# It puts Kalino in the user's Start menu too, the app of the version installed (kalino-agent.exe --app), and says how
# to have Kalino's window where this Windows lacks what it needs (the WebView2 Runtime).
# To remove Kalino: take its version's folder off the user's PATH, delete Kalino's folder (and the versions in it) and
# the folder the versions are in where it is another, Kalino in the Start menu (Kalino.lnk among the user's Programs),
# and the user's KALINO_INSTALL_DIR and KALINO_HOME where they are set.
#   KALINO_INSTALL_DIR  the folder the versions go into, each in versions\<version>\ there (Kalino's folder by
#                 default; kalino update names the one its version is kept in)
#   KALINO_HOME   Kalino's folder, its settings, keys and records in it (%LOCALAPPDATA%\Kalino by default); the
#                 versions go there too unless KALINO_INSTALL_DIR names another
#   KALINO_FROM   where the release is: a URL or a folder with SHA256SUMS and the packages (GitHub's latest release by
#                 default)
#   KALINO_NEWEST set: the newest version for this system is said, and nothing is installed (kalino update asks so)
#   KALINO_TIDY   the folder of an install an installer made, with KALINO_INSTALL_DIR the folder it is kept in (kalino
#                 names both as it starts): where the user's PATH leads to it, moved into the versions folder there
#                 where an earlier installer put it beside Kalino's files (the PATH led there), then the versions
#                 before it gone as an install has them go. Its new folder said where it was moved, nothing else said;
#                 nothing is downloaded.
# It all runs in a block of its own, and nothing calls exit: run by iex in the user's own PowerShell, it leaves that
# PowerShell's preferences and functions as they were, and an exit would close it. Plain ASCII: Windows PowerShell 5.1
# reads a file with no byte order mark in the system's code page.

& {

$ErrorActionPreference = 'Stop'
$ProgressPreference = 'SilentlyContinue'      # Invoke-WebRequest's progress bar makes a download many times slower
$Record = 'installed.txt'                     # in an install's folder: its package's SHA-256, then the files it put
$Versions = 'versions'                        # the versions folder, each version in it (crates/wire/src/folder.rs)

function Get-ReleaseFile([string]$From, [string]$Name, [string]$Work) {
    $out = Join-Path $Work $Name
    if ($From -match '^https?://') {
        # asked as Kalino: PowerShell's own name for itself says the system's version and the user's language
        Invoke-WebRequest -UseBasicParsing -UserAgent 'Kalino' -Uri "$From/$Name" -OutFile $out
    } else {
        Copy-Item -LiteralPath (Join-Path $From $Name) -Destination $out
    }
    $out
}

# The newest package for the platform in a release's SHA256SUMS, its tar.xz where this tar reads xz, else its zip:
# its SHA-256, its name and its version. A version is numbers parted by dots
# (crates/kalino/src/update.rs, numbers): a package named otherwise is none of this system's. The lines go by their
# names, where 0.10.0 comes before 0.9.0, so they are put in the order of their versions: every part written as twenty
# digits and the parts one lacks zeros, as install.sh orders them (1.2 = 1.2.0, 1.9 < 1.10).
function Find-Package([string]$Sums, [string]$Platform) {
    $forms = if ($XzTar) { 'tar\.xz|zip' } else { 'zip' }
    $pattern = "^([0-9a-f]{64})  (kalino-([0-9]+(\.[0-9]+)*)-$Platform\.($forms))$"
    $found = foreach ($line in Get-Content -LiteralPath $Sums) {
        if ($line -match $pattern) {
            $parts = @($Matches[3] -split '\.') + @('0') * 8
            $order = ($parts[0..7] | ForEach-Object { $_.PadLeft(20, '0') }) -join '.'
            [pscustomobject]@{ Sha = $Matches[1]; Name = $Matches[2]; Version = $Matches[3]; Order = $order
                               Xz = $Matches[5] -ne 'zip' }
        }
    }
    $found | Sort-Object Order, Xz | Select-Object -Last 1
}

# Windows' own tar (bsdtar, in Windows 10 since 1803), where it reads xz; none where it is missing or has no xz.
function Get-XzTar {
    if (-not $env:SystemRoot) { return '' }
    $tar = Join-Path $env:SystemRoot 'System32\tar.exe'
    if ((Test-Path -LiteralPath $tar) -and ((& $tar --version 2>$null) -match 'liblzma')) { $tar } else { '' }
}

$XzTar = Get-XzTar

# Whether the folder holds all that the package with this SHA-256 put there: what it wrote down there, every file of it.
function Test-Whole([string]$Folder, [string]$Sha) {
    $written = Join-Path $Folder $Record
    if (-not (Test-Path -LiteralPath $written -PathType Leaf)) { return $false }
    $lines = @(Get-Content -LiteralPath $written)
    if ($lines.Count -lt 2 -or $lines[0] -ne $Sha) { return $false }
    foreach ($file in $lines[1..($lines.Count - 1)]) {
        if (-not (Test-Path -LiteralPath (Join-Path $Folder $file) -PathType Leaf)) { return $false }
    }
    $true
}

# The files an install's record lists, those in its folder alone (none with .. in its path, none from a drive's root)
function Get-Listed([string]$Within) {
    @(Get-Content -LiteralPath (Join-Path $Within $Record) | Select-Object -Skip 1 | Where-Object {
        $_ -and -not (($_ -split '[\\/]') -contains '..') -and -not ([IO.Path]::IsPathRooted($_))
    })
}

# The package unpacked (or the install in $From copied, the files its record lists) beside the folder it goes to, on
# the same drive, then put in its place by a rename: a run cut short leaves no folder half made, and the system's
# temporary folder may be on another drive, where Windows PowerShell moves no folder. An install there before, one that
# lost a file, is moved aside first and removed after (as its record has it).
function Install-Folder([string]$Zip, [string]$Folder, [string]$Sha, [string]$From = '') {
    $parent = Split-Path -Parent $Folder
    New-Item -ItemType Directory -Path $parent -Force | Out-Null
    $unpacked = Join-Path $parent ((Split-Path -Leaf $Folder) + '.unpacking-' + [guid]::NewGuid())
    $aside = Join-Path $parent ((Split-Path -Leaf $Folder) + '.replaced-' + [guid]::NewGuid())
    try {
        if ($From) {
            foreach ($file in Get-Listed $From) {
                $to = Join-Path $unpacked $file
                New-Item -ItemType Directory -Path (Split-Path -Parent $to) -Force | Out-Null
                Copy-Item -LiteralPath (Join-Path $From $file) -Destination $to
            }
        } elseif ($Zip.EndsWith('.tar.xz')) {
            New-Item -ItemType Directory -Path $unpacked | Out-Null      # the package's top folder left out
            & $XzTar -xf $Zip -C $unpacked --strip-components 1
            if ($LASTEXITCODE -ne 0) { throw "$(Split-Path -Leaf $Zip) could not be unpacked (tar ended with $LASTEXITCODE)." }
        } else {
            Expand-Archive -LiteralPath $Zip -DestinationPath $unpacked
        }
        $root = (Get-Item -LiteralPath $unpacked).FullName
        $files = @(Get-ChildItem -LiteralPath $root -Recurse -File -Force | ForEach-Object { $_.FullName.Substring($root.Length + 1) })
        Set-Content -LiteralPath (Join-Path $root $Record) -Value (@($Sha) + $files) -Encoding Ascii
        if (Test-Path -LiteralPath $Folder) {
            try {
                Move-Item -LiteralPath $Folder -Destination $aside
            } catch {
                throw "$Folder is in use: close Kalino, then run this again."
            }
        }
        try {
            Move-Item -LiteralPath $unpacked -Destination $Folder
        } catch {
            if (Test-Path -LiteralPath $aside) { Move-Item -LiteralPath $aside -Destination $Folder }     # as it was
            throw
        }
    } finally {
        if (Test-Path -LiteralPath $unpacked) { Remove-Item -LiteralPath $unpacked -Recurse -Force -ErrorAction SilentlyContinue }
        if (Test-Path -LiteralPath (Join-Path $aside $Record) -PathType Leaf) { Remove-Version $aside }
    }
}

# A folder as Windows names it: a relative one from where this PowerShell is, and without the \\?\ in front that a
# program's own path has (kalino update hands over the folder its version is in so).
function Get-PlainFolder([string]$Path) {
    $plain = $Path -replace '^\\\\\?\\UNC\\', '\\' -replace '^\\\\\?\\', ''
    $ExecutionContext.SessionState.Path.GetUnresolvedProviderPathFromPSPath($plain)
}

# Whether the two folders are one: named alike, as Windows compares names (letters in either case), or, both there, a
# file made in the one seen in the other (a junction or a link leads from one to the other).
function Test-SameFolder([string]$A, [string]$B) {
    if ($A.TrimEnd('\') -eq $B.TrimEnd('\')) { return $true }
    if (-not (Test-Path -LiteralPath $A -PathType Container) -or -not (Test-Path -LiteralPath $B -PathType Container)) {
        return $false
    }
    $name = '.kalino-' + [guid]::NewGuid()
    try {
        New-Item -ItemType File -Path (Join-Path $A $name) | Out-Null
        Test-Path -LiteralPath (Join-Path $B $name)
    } catch {
        $false
    } finally {
        Remove-Item -LiteralPath (Join-Path $A $name) -Force -ErrorAction SilentlyContinue
    }
}

# Whether a name is a version's, as a version's folder is named: digits and dots
function Test-VersionName([string]$Name) {
    $Name -match '^[0-9.]+$'
}

# Whether a folder on the PATH is a version an installer put in one of the folders given: named as a version is, in
# the versions folder of one of them, or in one of them (as an earlier installer had it). Its name alone is read: a
# folder on the PATH may be on a drive that is slow to answer, or gone.
function Test-Version([string]$Entry, [string[]]$Kept) {
    $path = $Entry.TrimEnd('\')
    $at = $path.LastIndexOf('\')
    if ($at -lt 0 -or -not (Test-VersionName $path.Substring($at + 1))) { return $false }
    $parent = $path.Substring(0, $at)
    @($Kept | Where-Object { $parent -eq $_.TrimEnd('\') -or $parent -eq "$($_.TrimEnd('\'))\$Versions" }).Count -gt 0
}

# The user's PATH as the registry keeps it, its %VARIABLES% as written
function Get-UserPath {
    $key = [Microsoft.Win32.Registry]::CurrentUser.OpenSubKey('Environment')
    if (-not $key) { return '' }
    try { "$($key.GetValue('Path', '', [Microsoft.Win32.RegistryValueOptions]::DoNotExpandEnvironmentNames))" } finally { $key.Close() }
}

# The user's PATH (the registry's, its %VARIABLES% kept as written) with this version's folder first and none of an
# earlier version's in the folders given; running programs are told the environment changed.
function Set-UserPath([string]$Folder, [string[]]$Kept) {
    $key = [Microsoft.Win32.Registry]::CurrentUser.CreateSubKey('Environment')       # opened to write, made if missing
    $old = $key.GetValue('Path', '', [Microsoft.Win32.RegistryValueOptions]::DoNotExpandEnvironmentNames)
    $kept = @($old -split ';' | Where-Object { $_ -and -not (Test-Version $_ $Kept) })
    $key.SetValue('Path', ((@($Folder) + $kept) -join ';'), [Microsoft.Win32.RegistryValueKind]::ExpandString)
    $key.Close()
    [Environment]::SetEnvironmentVariable('KALINO_INSTALLED', '1', 'User')     # setting one broadcasts the change
    [Environment]::SetEnvironmentVariable('KALINO_INSTALLED', $null, 'User')
}

# KALINO_INSTALL_DIR kept in the user's environment, as the PATH is, so that a later run of this puts the versions
# where they are: the folder given, or none for the default one (an empty one removes the variable); running programs
# are told the environment changed.
function Set-UserInstallDir([string]$Folder) {
    if ("$([Environment]::GetEnvironmentVariable('KALINO_INSTALL_DIR', 'User'))" -ne $Folder) {
        [Environment]::SetEnvironmentVariable('KALINO_INSTALL_DIR', $Folder, 'User')
    }
}

# The install in the folder $Within gone, as its record has it: the files it lists, then the record, once none of them
# is left; then each folder they were in that is empty now, and the install's folder ([IO.Directory]::Delete removes a
# folder only when it is empty, and asks nothing). What the record does not list stays, and the folder it is in. What
# cannot be removed stays as it is: Kalino is installed already.
function Remove-Version([string]$Within) {
    try {
        $files = Get-Listed $Within
        foreach ($file in $files) {
            $path = Join-Path $Within $file
            if (Test-Path -LiteralPath $path -PathType Leaf) { Remove-Item -LiteralPath $path -Force -ErrorAction SilentlyContinue }
        }
        if (-not @($files | Where-Object { Test-Path -LiteralPath (Join-Path $Within $_) }).Count) {
            Remove-Item -LiteralPath (Join-Path $Within $Record) -Force -ErrorAction SilentlyContinue
        }
        # the folders the files were in, each after those in it
        $folders = @($files | ForEach-Object {
            $at = $_.Replace('/', '\')
            while (($i = $at.LastIndexOf('\')) -gt 0) {
                $at = $at.Substring(0, $i)
                $at
            }
        } | Sort-Object -Unique | Sort-Object Length -Descending)
        foreach ($folder in $folders) {
            try { [IO.Directory]::Delete((Join-Path $Within $folder)) } catch { }
        }
        try { [IO.Directory]::Delete($Within) } catch { }
    } catch { }
}

# Whether the folder is an install an installer made: named as a version is, with a record whose first line is a
# SHA-256
function Test-Installed([string]$Within) {
    $written = Join-Path $Within $Record
    (Test-VersionName (Split-Path -Leaf $Within)) -and (Test-Path -LiteralPath $written -PathType Leaf) -and
        ("$(@(Get-Content -LiteralPath $written -TotalCount 1))" -match '^[0-9a-f]{64}$')
}

# Whether a program of the install in the folder runs (Windows keeps such a program's files): one of the user's whose
# program is there (another's has no path to read)
function Test-Running([string]$Within) {
    $inside = $Within.TrimEnd('\', '/') + [IO.Path]::DirectorySeparatorChar
    @(Get-Process | Where-Object {
        try { $_.Path -and $_.Path.StartsWith($inside, [StringComparison]::OrdinalIgnoreCase) } catch { $false }
    }).Count -gt 0
}

# The versions an installer put in place before the one in the folder $Keep, gone now that the PATH leads to it: each
# install (Test-Installed) in the versions folder of each folder given and beside it (where an installer before put
# them). One a program of which runs stays, to go at a later start of this one (KALINO_TIDY). Of a folder given that is
# not the one the versions go into ($Into), the versions folder goes too once empty.
function Remove-Others([string]$Keep, [string[]]$Kept, [string]$Into) {
    foreach ($root in @($Kept | Select-Object -Unique)) {
        foreach ($within in @((Join-Path $root $Versions), $root)) {
            if (-not (Test-Path -LiteralPath $within -PathType Container)) { continue }
            foreach ($earlier in @(Get-ChildItem -LiteralPath $within -Directory -Force)) {
                $path = $earlier.FullName
                if ($path.TrimEnd('\') -eq $Keep.TrimEnd('\') -or -not (Test-Installed $path)) { continue }
                if (-not (Test-Running $path)) { Remove-Version $path }
            }
        }
        if (-not (Test-SameFolder $root $Into)) {
            try { [IO.Directory]::Delete((Join-Path $root $Versions)) } catch { }
        }
    }
}

# The install in $From, where the user's PATH leads to it, kept in the versions folder of $Install: where an earlier
# installer put it, copied there (the files its record lists) and put in place as an install is. Its folder there and
# whether it was copied now; nothing where the PATH leads elsewhere, where it lost a file (the installer run again mends
# it), or where a folder of its version there is not Kalino's.
function Move-Install([string]$From, [string]$Install) {
    $From = $From.TrimEnd('\')
    if (-not (Test-Installed $From)) { return }
    $folder = Join-Path (Join-Path $Install $Versions) (Split-Path -Leaf $From)
    $entries = @("$(Get-UserPath)" -split ';' | Where-Object { $_ } |
                 ForEach-Object { [Environment]::ExpandEnvironmentVariables($_).TrimEnd('\') })
    if (-not ($entries -contains $From -or $entries -contains $folder)) { return }
    $moved = $false
    if ($From -ne $folder) {
        $sha = "$(@(Get-Content -LiteralPath (Join-Path $From $Record) -TotalCount 1))"
        if (-not (Test-Whole $From $sha)) { return }
        if (-not (Test-Whole $folder $sha)) {
            if ((Test-Path -LiteralPath $folder) -and -not (Test-Path -LiteralPath (Join-Path $folder $Record) -PathType Leaf)) {
                return
            }
            Install-Folder '' $folder $sha $From
            $moved = $true
        }
    }
    [pscustomobject]@{ Folder = $folder; Moved = $moved }
}

# The agent that runs from $Folder, where one does, asked to quit as kalino stop asks it: a message to its tray window
# (class KalinoTray, the message registered as 'Kalino: quit', as crates/wire/src/signal.rs names them), which takes
# its icon out of the tray as it goes; then waited for a while. While it runs, its window's library
# (kalino_window.dll) is in use and the folder cannot be replaced.
function Stop-Agent([string]$Folder) {
    $running = @(Get-Process -Name 'kalino-agent' -ErrorAction SilentlyContinue | Where-Object {
        $_.Path -and ((Split-Path -Parent $_.Path) -eq $Folder.TrimEnd('\'))
    })
    if (-not $running.Count) { return }
    if (-not ('Kalino.TrayWindow' -as [type])) {
        Add-Type -Namespace Kalino -Name TrayWindow -MemberDefinition @'
[DllImport("user32.dll", CharSet = CharSet.Unicode)] public static extern IntPtr FindWindowEx(IntPtr parent, IntPtr after, string cls, IntPtr title);
[DllImport("user32.dll")] public static extern uint GetWindowThreadProcessId(IntPtr window, out uint pid);
[DllImport("user32.dll", CharSet = CharSet.Unicode)] public static extern uint RegisterWindowMessage(string name);
[DllImport("user32.dll")] public static extern bool PostMessage(IntPtr window, uint message, IntPtr w, IntPtr l);
'@
    }
    $quit = [Kalino.TrayWindow]::RegisterWindowMessage('Kalino: quit')
    $ids = @($running | ForEach-Object { [uint32]$_.Id })
    $after = [IntPtr]::Zero
    # any title (a null one: PowerShell would pass $null to a string as an empty title, which no window has)
    while (($found = [Kalino.TrayWindow]::FindWindowEx([IntPtr]::Zero, $after, 'KalinoTray', [IntPtr]::Zero)) -ne [IntPtr]::Zero) {
        $theirs = [uint32]0
        [Kalino.TrayWindow]::GetWindowThreadProcessId($found, [ref]$theirs) | Out-Null
        if ($ids -contains $theirs) {
            [Kalino.TrayWindow]::PostMessage($found, $quit, [IntPtr]::Zero, [IntPtr]::Zero) | Out-Null
        }
        $after = $found
    }
    foreach ($one in $running) { $one.WaitForExit(10000) | Out-Null }
}

# Kalino in the user's Start menu (Kalino.lnk among their Programs, or among $Programs): the app of the version in
# $Folder (kalino-agent.exe --app), with Kalino's icon beside it (kalino-mark.ico); made again at each install, for the
# version put in place. Nothing where the folder has no such agent, or this is no Windows with a Start menu.
function Set-StartMenu([string]$Folder, [string]$Programs = [Environment]::GetFolderPath('Programs')) {
    $agent = Join-Path $Folder 'kalino-agent.exe'
    if (-not $Programs -or -not (Test-Path -LiteralPath $agent -PathType Leaf)) { return }
    try {
        $link = (New-Object -ComObject WScript.Shell).CreateShortcut((Join-Path $Programs 'Kalino.lnk'))
        $link.TargetPath = $agent
        $link.Arguments = '--app'
        $link.WorkingDirectory = $Folder
        $link.Description = 'Kalino'
        $icon = Join-Path $Folder 'kalino-mark.ico'
        if (Test-Path -LiteralPath $icon -PathType Leaf) { $link.IconLocation = "$icon,0" }
        $link.Save()
    } catch {
        Write-Output "Kalino could not be put in the Start menu ($($_.Exception.Message)); run it as: kalino"
    }
}

# What the agent of the version in $Folder says of Kalino's window (kalino-agent.exe --window): nothing where it can be
# had here, else how to have it (the WebView2 Runtime, a line in the user's language), said as it says it.
function Test-Window([string]$Folder) {
    $agent = Join-Path $Folder 'kalino-agent.exe'
    if (-not (Test-Path -LiteralPath $agent -PathType Leaf)) { return }
    try {
        $said = & $agent --window 2>$null | Out-String
        if ($said.Trim()) { Write-Output $said.Trim() }
    } catch { }
}

function Install-Kalino {
    # Kalino's folder (KALINO_HOME, else the default one), kalino's to keep, and the folder the versions go into:
    # KALINO_INSTALL_DIR, else the one the user's environment keeps (a terminal opened before it was kept has it
    # not), else Kalino's folder
    $local = Join-Path $env:LOCALAPPDATA 'Kalino'
    $own = if ($env:KALINO_HOME) { Get-PlainFolder $env:KALINO_HOME } else { $local }
    $named = $env:KALINO_INSTALL_DIR
    if (-not $named) { $named = [Environment]::GetEnvironmentVariable('KALINO_INSTALL_DIR', 'User') }
    $install = if ($named) { Get-PlainFolder $named } else { $own }
    if ($env:KALINO_TIDY) {
        $tidied = Move-Install (Get-PlainFolder $env:KALINO_TIDY) $install
        if (-not $tidied) { return }
        $folder = $tidied.Folder
    } else {
        $from = if ($env:KALINO_FROM) { $env:KALINO_FROM } else { 'https://github.com/anycua/kalino/releases/latest/download' }
        $arch = if ($env:PROCESSOR_ARCHITEW6432) { $env:PROCESSOR_ARCHITEW6432 } else { $env:PROCESSOR_ARCHITECTURE }
        if ($arch -notin @('AMD64', 'ARM64')) { throw "Kalino's Windows programs are built for x86_64; this computer is $arch." }
        $platform = 'windows-x86_64'
        $protocols = [Net.ServicePointManager]::SecurityProtocol
        $work = Join-Path ([IO.Path]::GetTempPath()) ('kalino-' + [guid]::NewGuid())
        New-Item -ItemType Directory -Path $work | Out-Null
        try {
            # Windows PowerShell 5.1 offers what an old .NET did, which GitHub turns away: TLS 1.2 is added to it for
            # this run (the system's own choice, where that is what it goes by, has it already)
            if ($protocols -ne 0 -and -not ($protocols -band [Net.SecurityProtocolType]::Tls12)) {
                [Net.ServicePointManager]::SecurityProtocol = $protocols -bor [Net.SecurityProtocolType]::Tls12
            }
            $sums = Get-ReleaseFile $from 'SHA256SUMS' $work
            $package = Find-Package $sums $platform
            if (-not $package) { throw "The release at $from has no package for $platform." }
            $version = $package.Version
            if ($env:KALINO_NEWEST) {
                Write-Output $version
                return
            }
            $folder = Join-Path (Join-Path $install $Versions) $version
            # a folder of the version's name with no record in it is not Kalino's (the folder named may be one of the
            # user's)
            if ((Test-Path -LiteralPath $folder) -and -not (Test-Path -LiteralPath (Join-Path $folder $Record) -PathType Leaf)) {
                throw "$folder is not Kalino's (it has no $Record): move it, or set KALINO_INSTALL_DIR to another folder."
            }
            if (Test-Whole $folder $package.Sha) {
                Write-Output "Kalino $version is already here."
            } else {
                if ($from -match '^https?://') {
                    Write-Output "Downloading Kalino $version for $platform..."
                } else {
                    Write-Output "Installing Kalino $version for $platform from $from..."
                }
                $zip = Get-ReleaseFile $from $package.Name $work
                if ((Get-FileHash -Algorithm SHA256 -LiteralPath $zip).Hash.ToLower() -ne $package.Sha) {
                    throw "$($package.Name) did not come as the release has it (its SHA-256 differs)."
                }
                Stop-Agent $folder
                Install-Folder $zip $folder $package.Sha
            }
        } finally {
            [Net.ServicePointManager]::SecurityProtocol = $protocols
            Remove-Item -LiteralPath $work -Recurse -Force -ErrorAction SilentlyContinue
        }
    }
    # the versions of every folder an earlier install may have put them in leave the PATH (the one the user's
    # KALINO_INSTALL_DIR named before too); asked with the folder the versions go into there
    $previous = [Environment]::GetEnvironmentVariable('KALINO_INSTALL_DIR', 'User')
    $earlier = @(@($install, $local, $own, $previous) | Where-Object { $_ })
    Set-UserPath $folder $earlier
    $kept = if (Test-SameFolder $install $own) { '' } else { $install }
    # a tidy kalino asks for keeps the folder the user's own run of this chose: it changes nothing of their environment
    if (-not $env:KALINO_TIDY) { Set-UserInstallDir $kept }
    $env:Path = "$folder;$env:Path"
    Set-StartMenu $folder
    # the versions before this one gone, and the default folder too where that leaves it empty
    Remove-Others $folder $earlier $install
    if (-not (Test-SameFolder $install $local)) {
        try { [IO.Directory]::Delete($local) } catch { }
    }
    if (-not $env:KALINO_TIDY) {
        Test-Window $folder
        Write-Output "Kalino $(Split-Path -Leaf $folder) is in $folder, on your PATH. In a new terminal, run: kalino"
    } elseif ($tidied.Moved) {
        Write-Output $folder
    }
}

Install-Kalino

}
