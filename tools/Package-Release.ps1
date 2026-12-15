# Builds the portable zip: release\SExplorer-v<version>-portable.zip. Folder names of the PC
# that builds it are replaced inside the exe, so it carries no user name.
$ErrorActionPreference = 'Stop'
$repo = Split-Path $PSScriptRoot -Parent
$target = if ($env:SEXPLORER_RELEASE_TARGET) { $env:SEXPLORER_RELEASE_TARGET } else { Join-Path $repo 'target' }
$version = (Select-String -LiteralPath (Join-Path $repo 'Cargo.toml') -Pattern '^version = "(.+)"').Matches[0].Groups[1].Value

$flags = @('-C', 'target-feature=+crt-static')
foreach ($pair in @(@($env:USERPROFILE, 'home'), @($repo, 'SExplorer'), @($target, 'target'), @($target.Replace('\', '/'), 'target'))) {
    $flags += "--remap-path-prefix=$($pair[0])=$($pair[1])"
}
$env:CARGO_ENCODED_RUSTFLAGS = $flags -join [char]0x1f
$env:CARGO_TARGET_DIR = $target
Push-Location $repo
try { & cargo build --release --locked; if ($LASTEXITCODE) { throw 'The build failed.' } } finally { Pop-Location }

$exe = Join-Path $target 'release\SExplorer.exe'
$text = [Text.Encoding]::GetEncoding(28591).GetString([IO.File]::ReadAllBytes($exe))
$wide = [Text.Encoding]::Unicode.GetString([IO.File]::ReadAllBytes($exe))
foreach ($private in $env:USERNAME, $env:COMPUTERNAME) {
    if ($text.Contains($private) -or $wide.Contains($private)) { throw "The exe contains '$private'. Not packaged." }
}

$name = "SExplorer-v$version-portable"
$out = Join-Path $target 'package'
$folder = Join-Path $out 'SExplorer'
if (Test-Path -LiteralPath $folder) { Remove-Item -LiteralPath $folder -Recurse -Force }
New-Item -ItemType Directory -Force $folder | Out-Null
Copy-Item -LiteralPath $exe, (Join-Path $repo 'LICENSE') -Destination $folder
Copy-Item -Path (Join-Path $PSScriptRoot 'portable\*') -Destination $folder
$zip = Join-Path $out "$name.zip"
Compress-Archive -Path $folder -DestinationPath $zip -Force
"$zip"
(Get-FileHash -LiteralPath $zip -Algorithm SHA256).Hash
