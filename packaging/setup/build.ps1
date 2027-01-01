# Builds dist\OutSave-Setup.exe, dist\OutSave-portable.zip, dist\OutSave.streamDeckPlugin and dist\OutSave-FiveM.zip
# from finished outsave.exe and outsave-streamdeck.exe (in the same folder).
#   build.ps1           -> unsigned files
#   build.ps1 -Prepare  -> puts the programs to sign in dist\sign (GitHub Actions sends them to SignPath)
#   build.ps1 -Signed   -> builds from the signed programs in dist\signed, right after -Prepare
param(
    [string]$Exe = "target/release/outsave.exe",
    [switch]$Prepare,
    [switch]$Signed,
    [string]$Iscc
)
$ErrorActionPreference = "Stop"
$root = (Resolve-Path (Join-Path $PSScriptRoot "../..")).Path
$dist = Join-Path $root "dist"
$inner = Join-Path $root "target/uninstaller"
if (-not [IO.Path]::IsPathRooted($Exe)) { $Exe = Join-Path $root $Exe }
if ($Signed) { $Exe = Join-Path $dist "signed/outsave.exe" }
$deckExe = Join-Path (Split-Path $Exe) "outsave-streamdeck.exe"
foreach ($f in $Exe, $deckExe) {
    if (-not (Test-Path $f)) { throw "Missing $f. Run 'cargo build --release' first." }
}

$cargo = Get-Content (Join-Path $root "Cargo.toml") -Raw
if ($cargo -notmatch '(?m)^version\s*=\s*"(\d+\.\d+\.\d+)"') { throw "No version in Cargo.toml" }
$version = $Matches[1]

if (-not $Iscc) {
    # A fixed Inno Setup release, checked before it runs, in a portable folder of its own.
    $inno = Join-Path $root "target/inno-6.7.4"
    $Iscc = Join-Path $inno "ISCC.exe"
    if (-not (Test-Path $Iscc)) {
        $file = Join-Path $root "target/innosetup-6.7.4.exe"
        $ProgressPreference = "SilentlyContinue"
        Invoke-WebRequest "https://github.com/jrsoftware/issrc/releases/download/is-6_7_4/innosetup-6.7.4.exe" -OutFile $file -UseBasicParsing
        if ((Get-FileHash $file -Algorithm SHA256).Hash -ne "A549929319F9120716677C685535CA4671E4B937B5FDC87E2585F32D8EB30E8C") {
            throw "Inno Setup download has the wrong checksum"
        }
        Start-Process $file -Wait -ArgumentList "/PORTABLE=1", "/CURRENTUSER", "/VERYSILENT", "/SUPPRESSMSGBOXES", "/NORESTART", "/DIR=`"$inno`""
        if (-not (Test-Path $Iscc)) { throw "Inno Setup did not install" }
    }
}

New-Item -ItemType Directory -Force $dist | Out-Null

# The Stream Deck plugin is a zip file with one folder inside.
Add-Type -AssemblyName System.IO.Compression, System.IO.Compression.FileSystem
$deck = Join-Path $dist "OutSave.streamDeckPlugin"
$name = "com.reclip.recorder.sdPlugin"
$source = (Resolve-Path (Join-Path $root "packaging/streamdeck/$name")).Path
if (Test-Path $deck) { Remove-Item $deck -Force }
$zip = [IO.Compression.ZipFile]::Open($deck, "Create")
try {
    foreach ($f in Get-ChildItem $source -Recurse -File) {
        $entry = $name + "/" + $f.FullName.Substring($source.Length + 1).Replace("\", "/")
        if ($f.Name -eq "manifest.json") {
            $text = [IO.File]::ReadAllText($f.FullName) -replace '"Version": "[\d.]+"', "`"Version`": `"$version.0`""
            $w = New-Object IO.StreamWriter($zip.CreateEntry($entry).Open())
            $w.Write($text)
            $w.Dispose()
        } else {
            [void][IO.Compression.ZipFileExtensions]::CreateEntryFromFile($zip, $f.FullName, $entry)
        }
    }
    [void][IO.Compression.ZipFileExtensions]::CreateEntryFromFile($zip, $deckExe, "$name/outsave-streamdeck.exe")
    [void][IO.Compression.ZipFileExtensions]::CreateEntryFromFile($zip, (Join-Path $root "LICENSE"), "$name/LICENSE.txt")
    [void][IO.Compression.ZipFileExtensions]::CreateEntryFromFile($zip, (Join-Path $root "THIRD-PARTY.txt"), "$name/THIRD-PARTY.txt")
} finally {
    $zip.Dispose()
}

# The resource for FiveM servers: one folder, ready for "resources".
$fivem = Join-Path $dist "OutSave-FiveM.zip"
$source = (Resolve-Path (Join-Path $root "packaging/fivem/outsave")).Path
if (Test-Path $fivem) { Remove-Item $fivem -Force }
$zip = [IO.Compression.ZipFile]::Open($fivem, "Create")
try {
    foreach ($f in Get-ChildItem $source -Recurse -File) {
        $entry = "outsave/" + $f.FullName.Substring($source.Length + 1).Replace("\", "/")
        [void][IO.Compression.ZipFileExtensions]::CreateEntryFromFile($zip, $f.FullName, $entry)
    }
    [void][IO.Compression.ZipFileExtensions]::CreateEntryFromFile($zip, (Join-Path $root "LICENSE"), "outsave/LICENSE")
} finally {
    $zip.Dispose()
}

$options = "/Qp", "/DVersion=$version", "/DExe=$Exe", "/DDeck=$deck", "/DFiveM=$fivem", "/DOutDir=$dist"
$script = Join-Path $PSScriptRoot "outsave.iss"

if ($Prepare) {
    $sign = Join-Path $dist "sign"
    foreach ($d in $inner, $sign) {
        if (Test-Path $d) { Remove-Item $d -Recurse -Force }
        New-Item -ItemType Directory $d | Out-Null
    }
    # Inno Setup writes the inner program and stops with an error on purpose: it waits for the signature.
    # The error text must not end this script, so it is only kept for the message below.
    $ErrorActionPreference = "Continue"
    $text = & $Iscc @options "/DUninstallerDir=$inner" $script 2>&1 | Out-String
    $ErrorActionPreference = "Stop"
    $file = @(Get-ChildItem $inner -Filter *.e32)
    if ($file.Count -ne 1) { throw "Inno Setup did not write the uninstaller:`n$text" }
    Copy-Item $file[0].FullName (Join-Path $sign "OutSave-Uninstall.exe")
    Copy-Item $Exe (Join-Path $sign "outsave.exe")
    Copy-Item $deckExe (Join-Path $sign "outsave-streamdeck.exe")
    Write-Host "To sign: $sign"
    exit 0
}

if ($Signed) {
    $file = @(Get-ChildItem $inner -Filter *.e32)
    if ($file.Count -ne 1) { throw "Run build.ps1 -Prepare first" }
    Copy-Item (Join-Path $dist "signed/OutSave-Uninstall.exe") $file[0].FullName -Force
    $options += "/DUninstallerDir=$inner"
}
& $Iscc @options $script
if ($LASTEXITCODE -ne 0) { throw "Inno Setup failed ($LASTEXITCODE)" }

$portable = Join-Path $root "target/portable"
if (Test-Path $portable) { Remove-Item $portable -Recurse -Force }
New-Item -ItemType Directory -Force $portable | Out-Null
Copy-Item $Exe (Join-Path $portable "outsave.exe") -Force
Copy-Item $deck $portable -Force
Copy-Item $fivem $portable -Force
Copy-Item (Join-Path $root "LICENSE") (Join-Path $portable "LICENSE.txt") -Force
Copy-Item (Join-Path $root "THIRD-PARTY.txt") $portable -Force
Copy-Item (Join-Path $root "PRIVACY.md") (Join-Path $portable "PRIVACY.txt") -Force
Compress-Archive (Join-Path $portable "*") (Join-Path $dist "OutSave-portable.zip") -Force
Write-Host "Ready: $dist"
