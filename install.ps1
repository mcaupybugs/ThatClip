# Installs ThatClip on Windows for the current user. The app downloads its search model when it first opens.
& {
    $ErrorActionPreference = 'Stop'
    $ProgressPreference = 'SilentlyContinue'
    $release = if ($env:THATCLIP_RELEASE) { $env:THATCLIP_RELEASE } else { 'https://github.com/mcaupybugs/ThatClip/releases/latest/download' }
    $file = 'thatclip-windows-x64-setup.exe'
    $target = Join-Path $env:LOCALAPPDATA 'ThatClip'

    $work = Join-Path ([IO.Path]::GetTempPath()) ([Guid]::NewGuid())
    New-Item -ItemType Directory $work | Out-Null
    try {
        Write-Host 'Downloading ThatClip'
        [Net.ServicePointManager]::SecurityProtocol = [Net.SecurityProtocolType]::Tls12
        Invoke-WebRequest -UseBasicParsing "$release/$file" -OutFile "$work\$file"
        Invoke-WebRequest -UseBasicParsing "$release/SHA256SUMS" -OutFile "$work\sums"
        $line = Get-Content "$work\sums" | Where-Object { $_ -like "*$file" }
        $actual = (Get-FileHash "$work\$file" -Algorithm SHA256).Hash
        if (-not $line -or $actual -ne ($line -split '\s+')[0]) { throw 'The app was damaged on the way. Run this again.' }

        Get-Process thatclip -ErrorAction SilentlyContinue | Where-Object { $_.Path -like "$target\*" } | Stop-Process -Force
        $setup = Start-Process "$work\$file" -ArgumentList '/S' -Wait -PassThru
        if ($setup.ExitCode) { throw "The setup stopped with code $($setup.ExitCode)." }

        if (-not (Get-Command ffmpeg -ErrorAction SilentlyContinue)) {
            if (Get-Command winget -ErrorAction SilentlyContinue) {
                Write-Host 'Installing ffmpeg, which ThatClip reads videos with'
                winget install --id Gyan.FFmpeg --exact --source winget --accept-package-agreements --accept-source-agreements
            }
            $env:Path = [Environment]::GetEnvironmentVariable('Path', 'Machine') + ';' + [Environment]::GetEnvironmentVariable('Path', 'User')
            if (-not (Get-Command ffmpeg -ErrorAction SilentlyContinue)) {
                Write-Host 'ThatClip also needs ffmpeg to read videos. Get it from https://ffmpeg.org/download.html'
            }
        }
        if (-not $env:THATCLIP_NO_OPEN) { Start-Process "$target\thatclip.exe" }
        Write-Host 'ThatClip is installed.'
    }
    finally { Remove-Item -Recurse -Force $work -ErrorAction SilentlyContinue }
}
