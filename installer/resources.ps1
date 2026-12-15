# Writes and compiles the Windows resources (icon + version details) for both exes, for the release build.
# Usage (from the code folder): installer\resources.ps1 -Version 0.3.0 -OutDir <folder>
# Produces <OutDir>\rigpulse.res and <OutDir>\rigpulse-agent.res, linked in with `cargo rustc ... -C link-arg=<res>`.
# Runs on GitHub's build machine (and works locally); RigPulse itself never runs scripts.
param([Parameter(Mandatory)] [string] $Version, [Parameter(Mandatory)] [string] $OutDir)
$ErrorActionPreference = 'Stop'
$rc = Get-ChildItem "${env:ProgramFiles(x86)}\Windows Kits\10\bin\10.*\x64\rc.exe" | Sort-Object { [version]$_.Directory.Parent.Name } | Select-Object -Last 1
if (-not $rc) { throw 'rc.exe (Windows SDK) not found' }
New-Item -ItemType Directory -Force $OutDir | Out-Null
$icon = (Resolve-Path 'ui\assets\rigpulse.ico').Path.Replace('\', '\\')
$parts = ($Version.Split('.') + @('0', '0', '0', '0'))[0..3] -join ','
foreach ($exe in @(@{ Name = 'rigpulse'; Desc = 'RigPulse' }, @{ Name = 'rigpulse-agent'; Desc = 'RigPulse collector' })) {
    $rcFile = Join-Path $OutDir "$($exe.Name).rc"
    @"
1 ICON "$icon"
1 VERSIONINFO
FILEVERSION $parts
PRODUCTVERSION $parts
FILEOS 0x40004
FILETYPE 0x1
BEGIN
  BLOCK "StringFileInfo"
  BEGIN
    BLOCK "040904B0"
    BEGIN
      VALUE "CompanyName", "Seorex"
      VALUE "FileDescription", "$($exe.Desc)"
      VALUE "FileVersion", "$Version"
      VALUE "InternalName", "$($exe.Name)"
      VALUE "LegalCopyright", "Copyright (c) 2026 Seorex. MIT License."
      VALUE "OriginalFilename", "$($exe.Name).exe"
      VALUE "ProductName", "RigPulse"
      VALUE "ProductVersion", "$Version"
    END
  END
  BLOCK "VarFileInfo"
  BEGIN
    VALUE "Translation", 0x409, 1200
  END
END
"@ | Set-Content -Encoding ascii $rcFile
    & $rc.FullName /nologo /fo (Join-Path $OutDir "$($exe.Name).res") $rcFile
    if ($LASTEXITCODE -ne 0) { throw "rc.exe failed for $($exe.Name)" }
}
