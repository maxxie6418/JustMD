param(
    [Parameter(Mandatory)][string] $Repository,
    [Parameter(Mandatory)][string] $Commit
)

$ErrorActionPreference = 'Stop'
$PSNativeCommandUseErrorActionPreference = $true
$appDir = Join-Path $PSScriptRoot '..'
$releaseDir = Join-Path $appDir '..' 'release'
$pkg = Get-Content -LiteralPath (Join-Path $appDir 'package.json') -Raw | ConvertFrom-Json
$config = Get-Content -LiteralPath (Join-Path $appDir 'src-tauri' 'tauri.conf.json') -Raw | ConvertFrom-Json
$version = $pkg.version
$versionPattern = '(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)'
if ($version -notmatch "^$versionPattern$") {
    throw "Invalid release version: $version"
}

$tag = "v$version"
$base = "repos/$Repository/releases"
$releases = @(
    gh api "$($base)?per_page=100" --paginate --jq '.[] | @json' |
        ForEach-Object { ConvertFrom-Json -InputObject $_ }
)
$published = $releases | Where-Object {
    -not $_.draft -and -not $_.prerelease -and $_.tag_name -match "^v$versionPattern$" -and
        [version]($_.tag_name.Substring(1)) -ge [version]$version
}
if ($published) {
    Write-Host "A release at or above $tag is already published."
    return
}

$installer = "$($config.productName)_${version}_x64-setup.exe"
$portable = "$($config.productName)_${version}_x64-portable.exe"
$manifestPath = Join-Path $releaseDir 'latest.json'
$signaturePath = Join-Path $releaseDir "$installer.sig"
$manifest = Get-Content -LiteralPath $manifestPath -Raw | ConvertFrom-Json -AsHashtable
$signature = (Get-Content -LiteralPath $signaturePath -Raw).Trim()
$platform = $manifest.platforms['windows-x86_64']
$downloadUrl = "https://github.com/$Repository/releases/download/$tag/$([uri]::EscapeDataString($installer))"
$portableUrl = "https://github.com/$Repository/releases/download/$tag/$([uri]::EscapeDataString($portable))"
if ($manifest.version -ne $version -or $platform.url -cne $downloadUrl -or
    !$signature -or $platform.signature -cne $signature -or $manifest.portable_url -cne $portableUrl) {
    throw "The update manifest does not match $tag."
}
$macArchive = "$($config.productName)_${version}_aarch64.app.tar.gz"
$macDmg = "$($config.productName)_${version}_aarch64.dmg"
$macSignature = (Get-Content -LiteralPath (Join-Path $releaseDir "$macArchive.sig") -Raw).Trim()
if (!$macSignature) { throw "Missing Apple Silicon update signature." }
$manifest.platforms['darwin-aarch64'] = @{
    url = "https://github.com/$Repository/releases/download/$tag/$([uri]::EscapeDataString($macArchive))"
    signature = $macSignature
}
$names = @($installer, $portable, "$installer.sig", $macDmg, $macArchive, "$macArchive.sig", 'latest.json')
$files = $names | ForEach-Object { Get-Item -LiteralPath (Join-Path $releaseDir $_) }

$draft = $releases | Where-Object { $_.tag_name -eq $tag } | Select-Object -First 1
if (!$draft) {
    $draft = gh api --method POST $base -f "tag_name=$tag" -f "target_commitish=$Commit" `
        -f "name=JustMD $tag" -F draft=true -F generate_release_notes=true | ConvertFrom-Json
}
if (!$draft.draft -or $draft.target_commitish -ne $Commit) {
    throw "$tag already belongs to a different release or commit."
}

$manifest.notes = $draft.body
$manifest | ConvertTo-Json -Depth 5 | Set-Content -LiteralPath $manifestPath -Encoding utf8
gh release upload $tag @($files.FullName) --repo $Repository --clobber

$assets = gh api "$base/$($draft.id)/assets" | ConvertFrom-Json
foreach ($file in $files) {
    $file.Refresh()
    $asset = $assets | Where-Object { $_.name -ceq $file.Name } | Select-Object -First 1
    $digest = "sha256:$((Get-FileHash -LiteralPath $file.FullName).Hash.ToLowerInvariant())"
    if (!$asset -or $asset.state -ne 'uploaded' -or $asset.size -ne $file.Length -or
        $asset.digest -cne $digest) {
        throw "Release asset verification failed for $($file.Name)."
    }
}

$publishedRelease = gh api --method PATCH "$base/$($draft.id)" -F draft=false -f make_latest=true |
    ConvertFrom-Json
Write-Host "Published $($publishedRelease.html_url)"
