# Builds the Microsoft Store package from a finished outsave.exe.
#   build.ps1            -> dist\msix\OutSave_<version>_x64.msix (needs the Windows SDK)
#   build.ps1 -Install   -> installs OutSave as a packaged app on this PC for testing
#                           (needs Developer Mode, but no SDK and no certificate)
param(
    [string]$Exe = "target\release\outsave.exe",
    [switch]$Install
)
$ErrorActionPreference = "Stop"
$root = (Resolve-Path (Join-Path $PSScriptRoot "../..")).Path
if (-not [IO.Path]::IsPathRooted($Exe)) { $Exe = Join-Path $root $Exe }
if (-not (Test-Path $Exe)) { throw "Missing $Exe. Run 'cargo build --release' first." }

$cargo = Get-Content (Join-Path $root "Cargo.toml") -Raw
if ($cargo -notmatch '(?m)^version\s*=\s*"(\d+)\.(\d+)\.(\d+)"') { throw "No version in Cargo.toml" }
# The Store rejects versions that start with 0 and keeps the last number for itself,
# so the package is always one major version ahead: 0.6.1 -> 1.6.1.0.
$version = "{0}.{1}.{2}.0" -f ([int]$Matches[1] + 1), $Matches[2], $Matches[3]

$id = Get-Content (Join-Path $PSScriptRoot "identity.json") -Raw | ConvertFrom-Json
$esc = { param($s) [Security.SecurityElement]::Escape($s) }
$xml = [IO.File]::ReadAllText((Join-Path $PSScriptRoot "AppxManifest.xml"))
$xml = $xml.Replace("{NAME}", (& $esc $id.Name)).Replace("{PUBLISHER}", (& $esc $id.Publisher))
$xml = $xml.Replace("{PUBLISHER_NAME}", (& $esc $id.PublisherDisplayName)).Replace("{VERSION}", $version)

$out = Join-Path $root "dist/msix"
$layout = Join-Path $out "layout"
New-Item -ItemType Directory -Force (Join-Path $layout "Assets") | Out-Null
Copy-Item $Exe (Join-Path $layout "outsave.exe") -Force
$deck = Join-Path $root "dist/OutSave.streamDeckPlugin"   # made by packaging\setup\build.ps1
if (Test-Path $deck) { Copy-Item $deck $layout -Force }
Copy-Item (Join-Path $PSScriptRoot "Assets/*.png") (Join-Path $layout "Assets") -Force
[IO.File]::WriteAllText((Join-Path $layout "AppxManifest.xml"), $xml)

if ($Install) {
    Add-AppxPackage -Register (Join-Path $layout "AppxManifest.xml") -ForceApplicationShutdown
    Write-Host "Installed. Open OutSave from the Start menu."
    return
}

$tool = Get-ChildItem "${env:ProgramFiles(x86)}\Windows Kits\10\bin\*\x64\makeappx.exe" -ErrorAction SilentlyContinue |
    Sort-Object { [version]$_.Directory.Parent.Name } | Select-Object -Last 1
if (-not $tool) { throw "makeappx.exe not found. Install the Windows SDK, or let GitHub Actions build the package." }
$msix = Join-Path $out "OutSave_${version}_x64.msix"
& $tool.FullName pack /o /d $layout /p $msix
if ($LASTEXITCODE -ne 0) { throw "makeappx failed ($LASTEXITCODE)" }
Write-Host "Ready: $msix"
