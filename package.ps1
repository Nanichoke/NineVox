# Đóng gói một bản phát hành vào target\dist: file zip và file .sha256 của nó.
# Cách dùng nằm ở README, mục "Phát hành một bản". Không đụng tới target\release nên NineVox đang mở cũng chạy được.
$ErrorActionPreference = 'Stop'
Set-Location $PSScriptRoot
$version = (Select-String Cargo.toml -Pattern '^version = "(.+)"').Matches[0].Groups[1].Value
$zip = "NineVox-$version-windows-x64.zip"

# crt-static: chạy được trên máy chưa cài Visual C++ Redistributable.
# remap-path-prefix: không ghi đường dẫn của máy build vào exe.
$cargo = if ($env:CARGO_HOME) { $env:CARGO_HOME } else { "$env:USERPROFILE\.cargo" }
$flags = '-Ctarget-feature=+crt-static', "--remap-path-prefix=$cargo=cargo", "--remap-path-prefix=$PSScriptRoot=."
$env:CARGO_ENCODED_RUSTFLAGS = $flags -join [char]0x1f
$env:CARGO_TARGET_DIR = "$PSScriptRoot\target\package"
cargo build --release --locked --bins
if ($LASTEXITCODE -ne 0) { throw 'Build failed' }

$built = "$env:CARGO_TARGET_DIR\release"
$exes = "$built\ninevox.exe", "$built\ninevox-beatrice.exe"
foreach ($exe in $exes) {
    $text = [Text.Encoding]::GetEncoding(28591).GetString([IO.File]::ReadAllBytes($exe))
    foreach ($private in $PSScriptRoot, $env:USERPROFILE) {
        if ($text.IndexOf($private, [StringComparison]::OrdinalIgnoreCase) -ge 0) { throw "$exe contains $private" }
    }
}

$dist = New-Item -ItemType Directory -Force target\dist
$files = $exes + 'LICENSE', 'THIRD-PARTY-NOTICES.md', 'THIRD-PARTY-LICENSES.txt', 'README.md', 'README.en.md'
Compress-Archive -Force -DestinationPath "$dist\$zip" -Path $files
$hash = (Get-FileHash "$dist\$zip" -Algorithm SHA256).Hash.ToLower()
[IO.File]::WriteAllText("$dist\$zip.sha256", "$hash  $zip`n")
Get-ChildItem $dist -Filter "$zip*" | Select-Object Name, Length
"SHA-256: $hash"
