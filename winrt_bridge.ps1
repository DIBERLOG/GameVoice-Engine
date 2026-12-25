# Persistent local Windows OCR and speech bridge. Run with Windows PowerShell 5.1.
$ErrorActionPreference = 'Stop'
[Console]::InputEncoding = New-Object System.Text.UTF8Encoding($false)
[Console]::OutputEncoding = New-Object System.Text.UTF8Encoding($false)
Add-Type -AssemblyName System.Runtime.WindowsRuntime
$null = [Windows.Storage.StorageFile,Windows.Storage,ContentType=WindowsRuntime]
$null = [Windows.Storage.Streams.IRandomAccessStream,Windows.Storage.Streams,ContentType=WindowsRuntime]
$null = [Windows.Graphics.Imaging.BitmapDecoder,Windows.Graphics.Imaging,ContentType=WindowsRuntime]
$null = [Windows.Graphics.Imaging.SoftwareBitmap,Windows.Graphics.Imaging,ContentType=WindowsRuntime]
$null = [Windows.Media.Ocr.OcrEngine,Windows.Foundation,ContentType=WindowsRuntime]
$null = [Windows.Media.Ocr.OcrResult,Windows.Foundation,ContentType=WindowsRuntime]
$null = [Windows.Globalization.Language,Windows.Globalization,ContentType=WindowsRuntime]
$asTask = [System.WindowsRuntimeSystemExtensions].GetMethods() | Where-Object { $_.Name -eq 'AsTask' -and $_.IsGenericMethod -and $_.GetParameters().Count -eq 1 -and $_.GetParameters()[0].ParameterType.Name -eq 'IAsyncOperation`1' } | Select-Object -First 1
function Await($operation, [Type]$type) {
    $task = $asTask.MakeGenericMethod($type).Invoke($null, @($operation))
    if (-not $task.Wait(15000)) { throw 'WinRT operation timed out' }
    return $task.Result
}
$ocr = $null
$ocrLang = ''
while ($null -ne ($line = [Console]::ReadLine())) {
    try {
        $req = ConvertFrom-Json $line
        switch ($req.op) {
            'info' {
                $data = @{
                    languages = @([Windows.Media.Ocr.OcrEngine]::AvailableRecognizerLanguages | ForEach-Object {$_.LanguageTag})
                }
            }
            'ocr' {
                if ($null -eq $ocr -or $ocrLang -ne $req.language) {
                    $lang = New-Object Windows.Globalization.Language($req.language)
                    $ocr = [Windows.Media.Ocr.OcrEngine]::TryCreateFromLanguage($lang)
                    if ($null -eq $ocr) { throw 'OCR language is not installed' }
                    $ocrLang = $req.language
                }
                $file = Await ([Windows.Storage.StorageFile]::GetFileFromPathAsync($req.path)) ([Windows.Storage.StorageFile])
                $stream = Await ($file.OpenAsync([Windows.Storage.FileAccessMode]::Read)) ([Windows.Storage.Streams.IRandomAccessStream])
                try {
                    $decoder = Await ([Windows.Graphics.Imaging.BitmapDecoder]::CreateAsync($stream)) ([Windows.Graphics.Imaging.BitmapDecoder])
                    $bitmap = Await ($decoder.GetSoftwareBitmapAsync()) ([Windows.Graphics.Imaging.SoftwareBitmap])
                    try {
                        $res = Await ($ocr.RecognizeAsync($bitmap)) ([Windows.Media.Ocr.OcrResult])
                        $data = @{text=(@($res.Lines | ForEach-Object {$_.Text}) -join "`n")}
                    } finally { $bitmap.Dispose() }
                } finally { $stream.Dispose() }
            }
            default { throw 'Unknown operation' }
        }
        [Console]::WriteLine((ConvertTo-Json -Compress -Depth 6 @{ok=$true;data=$data}))
    } catch {
        [Console]::WriteLine((ConvertTo-Json -Compress @{ok=$false;error=$_.Exception.Message}))
    }
}
