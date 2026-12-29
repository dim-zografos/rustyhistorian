#requires -Version 7.5
# Copyright 2026 Dimitrios Zografos
# SPDX-License-Identifier: Apache-2.0

[CmdletBinding(DefaultParameterSetName='Store')]
param(
    [Parameter(Mandatory,ParameterSetName='Store')][string]$ReaderThumbprint,
    [Parameter(Mandatory,ParameterSetName='Pem')][string]$PemDirectory,
    [Parameter(Mandatory,ParameterSetName='Pem')][string]$CurlPath,
    [ValidateRange(1,65535)][int]$Port=8086,
    [switch]$AsJson
)
$ErrorActionPreference='Stop'
$uri = "https://127.0.0.1:$Port/v2/history/query"
$body = @{
    mode='raw'
    tag='8'
    range=@{start_ns='1735689600000000000';end_ns='1735689660000000000'}
    version='original'
    max_rows=512
} | ConvertTo-Json -Depth 4
if ($PSCmdlet.ParameterSetName -eq 'Pem') {
    # Use a verified executable with PEM support. No system trust changes.
    if (![IO.Path]::IsPathFullyQualified($CurlPath) -or !(Test-Path -LiteralPath $CurlPath -PathType Leaf)) {
        throw 'Pass an absolute path to the trusted curl binary.'
    }
    $arguments = @('-q','--noproxy','*','--silent','--show-error','--fail-with-body','--http1.1','--tlsv1.3',
        '--max-time','15','--max-filesize','8388608','--cacert',(Join-Path $PemDirectory 'ca.pem'),
        '--cert',(Join-Path $PemDirectory 'reader.pem'),'--key',(Join-Path $PemDirectory 'reader.key'),
        '--json','@-',$uri)
    $response = $body | & $CurlPath @arguments
    if ($LASTEXITCODE) { throw 'History request failed.' }
    $page = $response | ConvertFrom-Json
} else {
    if ($ReaderThumbprint -notmatch '^[0-9a-f]{40}$') { throw 'Expected a certificate store thumbprint.' }
    $cert = Get-Item -LiteralPath "Cert:\CurrentUser\My\$ReaderThumbprint"
    if (!$cert.HasPrivateKey) { throw 'Reader private key required.' }
    $page=Invoke-RestMethod -Uri $uri -Method Post -Certificate $cert -SslProtocol Tls13 -Body $body -ContentType 'application/json' -MaximumRedirection 0 -ConnectionTimeoutSeconds 10 -OperationTimeoutSeconds 20
}
if ($page.rows -isnot [array]) { throw 'Expected raw history rows.' }
if ($AsJson) { ConvertTo-Json -InputObject $page.rows -Depth 12 -Compress } else { $page.rows }
if ($page.next) { Write-Warning 'Additional rows available. Repeat the same query with after set to next.' }
