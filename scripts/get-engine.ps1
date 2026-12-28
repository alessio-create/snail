# Gets what Snail needs to write down speech, into Snail's folder (%USERPROFILE%\.snail, or SNAIL_HOME):
# the whisper.cpp server and two models. Everything then runs on this computer; nothing you say leaves it.
#
#   .\get-engine.ps1        the NVIDIA build when an NVIDIA card is here (about 1.3 GB in all), else the processor build (about 0.6 GB)
#   .\get-engine.ps1 -Cpu   the processor build, whatever the card
#
# Each file is checked against the checksum its publisher gives. A file already there is left alone.
param([switch]$Cpu)
$ErrorActionPreference = 'Stop'

$snail = if ($env:SNAIL_HOME) { $env:SNAIL_HOME } else { Join-Path $env:USERPROFILE '.snail' }
$nvidia = -not $Cpu -and [bool](Get-Command nvidia-smi -ErrorAction SilentlyContinue)
$whisper = 'https://github.com/ggml-org/whisper.cpp/releases/download/b5907'
$engine = if ($nvidia) {
    @{ url = "$whisper/whisper-bin-win-cuda-12.4.0-x64.zip"; sha256 = '34f872ce724ca1ff0a4afca481853e5ee74250f8cb22153e499f953562846039' }
} else {
    @{ url = "$whisper/whisper-bin-x64.zip"; sha256 = 'ecca07b277d943e9b9f4712856a144b857271a6b333104e511e1988e80db582b' }
}
$models = @(
    @{ name = 'ggml-large-v3-turbo-q5_0.bin'; url = 'https://huggingface.co/ggerganov/whisper.cpp/resolve/5359861c739e955e79d9a303bcbc70fb988958b1/ggml-large-v3-turbo-q5_0.bin'; sha256 = '394221709cd5ad1f40c46e6031ca61bce88931e6e088c188294c6d5a55ffa7e2' },
    @{ name = 'ggml-silero-v5.1.2.bin'; url = 'https://huggingface.co/ggml-org/whisper-vad/resolve/9ffd54a1e1ee413ddf265af9913beaf518d1639b/ggml-silero-v5.1.2.bin'; sha256 = '29940d98d42b91fbd05ce489f3ecf7c72f0a42f027e4875919a28fb4c04ea2cf' }
)

# curl.exe comes with Windows 10 and 11: it takes up a broken download where it stopped.
function Get-Checked($url, $sha256, $to) {
    Write-Host "Downloading $(Split-Path $to -Leaf)"
    curl.exe --location --fail --retry 3 --continue-at - --output "$to.part" $url
    if ($LASTEXITCODE -ne 0) { throw "Download failed: $url" }
    if ((Get-FileHash "$to.part" -Algorithm SHA256).Hash -ne $sha256) {
        Remove-Item "$to.part"
        throw "The file from $url is not the one expected (checksum differs). Nothing was installed from it."
    }
    Move-Item "$to.part" $to -Force
}

New-Item -ItemType Directory -Force (Join-Path $snail 'engine'), (Join-Path $snail 'models') | Out-Null

if (Test-Path (Join-Path $snail 'engine\whisper-server.exe')) {
    Write-Host 'The speech engine is already there.'
} else {
    $zip = Join-Path $snail 'engine.zip'
    $open = Join-Path $snail 'engine.unpacked'
    Get-Checked $engine.url $engine.sha256 $zip
    Expand-Archive $zip $open -Force
    # The server sits in a folder inside the zip, next to the libraries it needs: they all go together.
    $server = Get-ChildItem $open -Recurse -Filter 'whisper-server.exe' | Select-Object -First 1
    if (-not $server) { throw 'whisper-server.exe is not in the downloaded zip.' }
    Copy-Item (Join-Path $server.DirectoryName '*') (Join-Path $snail 'engine') -Recurse -Force
    Remove-Item $zip, $open -Recurse -Force
}

foreach ($model in $models) {
    $to = Join-Path $snail "models\$($model.name)"
    if (Test-Path $to) { Write-Host "$($model.name) is already there." } else { Get-Checked $model.url $model.sha256 $to }
}

Write-Host "Done: Snail's speech engine is in $snail. Start Snail."
