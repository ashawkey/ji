# irm https://raw.githubusercontent.com/ashawkey/ji/main/install.ps1 | iex
& {
    $ErrorActionPreference = 'Stop'

    # Read the machine architecture, even when PowerShell runs under emulation.
    $machine = 'HKEY_LOCAL_MACHINE\SYSTEM\CurrentControlSet\Control\Session Manager\Environment'
    $arch = [Microsoft.Win32.Registry]::GetValue($machine, 'PROCESSOR_ARCHITECTURE', $null)
    $asset = switch ($arch) {
        'AMD64' { 'ji-windows-x86_64.exe' }
        'ARM64' { 'ji-windows-aarch64.exe' }
        default { throw "Unsupported architecture: $arch" }
    }

    $releases = 'https://github.com/ashawkey/ji/releases'
    $url = "$releases/latest/download"
    if ($env:JI_VERSION) {
        if ($env:JI_VERSION -cnotmatch '^v[0-9]+\.[0-9]+\.[0-9]+\z') {
            throw 'Expected JI_VERSION=vX.Y.Z'
        }
        $url = "$releases/download/$env:JI_VERSION"
    }

    function Get-Asset($name, $destination) {
        if ($env:JI_ASSET_DIR) {
            Copy-Item -LiteralPath (Join-Path $env:JI_ASSET_DIR $name) -Destination $destination
            return
        }

        # Windows PowerShell can follow redirects to HTTP. Check each hop instead.
        $uri = [uri]"$url/$name"
        for ($i = 0; $i -lt 10; $i++) {
            if ($uri.Scheme -ne 'https') { throw "Non-HTTPS redirect for $name" }
            $request = [Net.WebRequest]::Create($uri)
            $request.AllowAutoRedirect = $false
            $request.UserAgent = 'ji-installer'
            $response = $request.GetResponse()
            try {
                if ([int]$response.StatusCode -in 301, 302, 303, 307, 308) {
                    $uri = [uri]::new($uri, $response.Headers['Location'])
                    continue
                }
                if ([int]$response.StatusCode -ne 200) { throw "Failed to download $name" }
                $file = [IO.File]::Create($destination)
                try { $response.GetResponseStream().CopyTo($file) }
                finally { $file.Dispose() }
                return
            } finally {
                $response.Dispose()
            }
        }
        throw "Too many redirects for $name"
    }

    $dir = $env:JI_INSTALL_DIR
    if (!$dir) { $dir = Join-Path $env:LOCALAPPDATA 'Programs\ji' }
    $dir = $ExecutionContext.SessionState.Path.GetUnresolvedProviderPathFromPSPath($dir)
    $target = Join-Path $dir 'ji.exe'
    $tmp = Join-Path $dir ([IO.Path]::GetRandomFileName())
    $binary = Join-Path $tmp $asset
    $sums = Join-Path $tmp 'SHA256SUMS'
    [void][IO.Directory]::CreateDirectory($tmp)
    try {
        $protocol = [Net.ServicePointManager]::SecurityProtocol
        try {
            if (!$env:JI_ASSET_DIR -and $PSVersionTable.PSVersion.Major -eq 5) {
                [Net.ServicePointManager]::SecurityProtocol = [Net.SecurityProtocolType]::Tls12
            }
            Get-Asset 'SHA256SUMS' $sums
            Get-Asset $asset $binary
        } finally {
            [Net.ServicePointManager]::SecurityProtocol = $protocol
        }

        $pattern = '^([0-9a-fA-F]{64})  ' + [regex]::Escape($asset) + '$'
        $expected = @(foreach ($line in [IO.File]::ReadLines($sums)) {
            if ($line -cmatch $pattern) { $Matches[1] }
        })
        if ($expected.Count -ne 1) { throw "Expected one SHA256SUMS entry for $asset" }
        if ((Get-FileHash -LiteralPath $binary -Algorithm SHA256).Hash -ne $expected[0]) {
            throw "SHA-256 mismatch for $asset"
        }

        # Stage on the same volume so a failed upgrade leaves ji.exe intact.
        if ([IO.File]::Exists($target)) {
            [IO.File]::Replace($binary, $target, (Join-Path $tmp 'old.exe'))
        } else {
            [IO.File]::Move($binary, $target)
        }
    } finally {
        Remove-Item -LiteralPath $tmp -Recurse -Force
    }

    function Add-JiPath([string]$value) {
        foreach ($entry in $value.Split(';')) {
            if ([Environment]::ExpandEnvironmentVariables($entry).TrimEnd('\') -eq $dir.TrimEnd('\')) {
                return $value
            }
        }
        if ($value -and !$value.EndsWith(';')) { $value += ';' }
        return $value + $dir
    }

    $env:Path = Add-JiPath $env:Path
    if (!$env:JI_INSTALL_DIR) {
        # Preserve unexpanded variables and the registry type of the user's PATH.
        $key = [Microsoft.Win32.Registry]::CurrentUser.CreateSubKey('Environment')
        try {
            $path = $key.GetValue('Path', $null, 'DoNotExpandEnvironmentNames')
            $updated = Add-JiPath $path
            if ($updated -ne $path) {
                $kind = if ($null -eq $path) { 'ExpandString' } else { $key.GetValueKind('Path') }
                $key.SetValue('Path', $updated, $kind)
            }
        } finally {
            $key.Dispose()
        }
    }
    Write-Host "Installed $target"
}
