# Installa xbot-worker su Windows e lo collega al server XBot.
#
#   $env:XBOT_BIGLIETTO = '<biglietto>'
#   powershell -ExecutionPolicy Bypass -File .\installa-worker.ps1 -Url https://xbot.srv1318511.hstgr.cloud -Nome xbox
#
# Il biglietto (15 minuti, un solo uso) si prende nell'app: Impostazioni, Computer, Collega.
# Non va scritto in questo file. Lo script lo passa al processo con XBOT_BIGLIETTO, non come argomento.
#
# Copia xbot-worker.exe in %LOCALAPPDATA%\XBot, esegue enroll (genere windows, capacita turni e file)
# e registra l'attivita pianificata XBotWorker: parte all'accesso dell'utente e rilancia run se esce.
# Gira con l'utente che la installa, cosi vede i client (claude, agent, codex, gemini, grok) gia autenticati.
#
# -SoloAvvio non ripete enroll: serve se credenziale.json c'e gia.
# Il tunnel VNC e il terminale del PC non passano da qui.

[CmdletBinding()]
param(
    [string]$Url = "https://xbot.srv1318511.hstgr.cloud",
    [string]$Biglietto = $env:XBOT_BIGLIETTO,
    [string]$Nome = "xbox",
    [int]$Posti = 2,
    [string]$Programma = "",
    [string]$Cartella = "",
    [switch]$SoloAvvio
)

$ErrorActionPreference = "Stop"
$TaskName = "XBotWorker"

function Fail([string]$Messaggio) {
    Write-Error $Messaggio
    exit 1
}

if (-not $Cartella) {
    $Cartella = Join-Path $env:USERPROFILE ".xbot\worker"
}
if ($Nome.Length -lt 1 -or $Nome.Length -gt 80) {
    Fail "Nome: da 1 a 80 caratteri"
}
if ($Posti -lt 1 -or $Posti -gt 4) {
    Fail "Posti: da 1 a 4"
}
if ($Url -notmatch '^https?://') {
    Fail "Url non valido: serve http:// o https://"
}

if (-not $Programma) {
    $accanto = Join-Path $PSScriptRoot "xbot-worker.exe"
    if (Test-Path -LiteralPath $accanto) {
        $Programma = $accanto
    } else {
        $cmd = Get-Command "xbot-worker.exe" -ErrorAction SilentlyContinue
        if ($cmd) { $Programma = $cmd.Source }
    }
}
if (-not $Programma -or -not (Test-Path -LiteralPath $Programma)) {
    Fail "manca xbot-worker.exe: mettilo accanto a questo script oppure passa -Programma"
}

$dest = Join-Path $env:LOCALAPPDATA "XBot"
New-Item -ItemType Directory -Force -Path $dest | Out-Null
$exe = Join-Path $dest "xbot-worker.exe"
Copy-Item -LiteralPath $Programma -Destination $exe -Force
New-Item -ItemType Directory -Force -Path (Join-Path $Cartella "log") | Out-Null

if (-not $env:HOME) { $env:HOME = $env:USERPROFILE }
$env:XBOT_WORKER_CARTELLA = $Cartella

$credenziale = Join-Path $Cartella "credenziale.json"
if ($SoloAvvio) {
    if (-not (Test-Path -LiteralPath $credenziale)) {
        Fail "manca la credenziale in $credenziale : serve un biglietto, senza -SoloAvvio"
    }
    Write-Host "enroll gia fatto: avvio soltanto"
} elseif ($Biglietto) {
    if (Test-Path -LiteralPath $credenziale) {
        Write-Host "credenziale gia presente: un enroll nuovo registra un'altra macchina"
    }
    $env:XBOT_BIGLIETTO = $Biglietto
    & $exe enroll $Url --nome $Nome --posti "$Posti" --cartella $Cartella
    $codice = $LASTEXITCODE
    Remove-Item Env:\XBOT_BIGLIETTO -ErrorAction SilentlyContinue
    if ($codice -ne 0) { Fail "enroll uscito con codice $codice" }
    if (Get-Command icacls -ErrorAction SilentlyContinue) {
        $prima = $ErrorActionPreference
        $ErrorActionPreference = "Continue"
        & icacls $credenziale /inheritance:r /grant:r "${env:USERNAME}:(R,W)" | Out-Null
        $ErrorActionPreference = $prima
    }
} elseif (Test-Path -LiteralPath $credenziale) {
    Write-Host "credenziale gia presente: non ripeto enroll"
} else {
    Fail "manca il biglietto. Nell'app: Impostazioni, Computer, Collega. Poi `$env:XBOT_BIGLIETTO = '<biglietto>' e rilancia."
}

$launcher = Join-Path $dest "avvia-worker.ps1"
$logDir = Join-Path $Cartella "log"
# Il PATH dell'installazione: l'attivita all'accesso a volte non vede i binari dell'utente.
$PathSalvato = $env:PATH.Replace("'", "''")
@"
`$ErrorActionPreference = 'Continue'
`$env:XBOT_WORKER_CARTELLA = '$Cartella'
`$env:XBOT_LOG = 'info'
`$env:PATH = '$PathSalvato'
if (-not `$env:HOME) { `$env:HOME = `$env:USERPROFILE }
New-Item -ItemType Directory -Force -Path '$logDir' | Out-Null
while (`$true) {
    & '$exe' run 1>> '$logDir\worker.log' 2>> '$logDir\worker.err.log'
    Start-Sleep -Seconds 10
}
"@ | Set-Content -LiteralPath $launcher -Encoding UTF8

$utente = [System.Security.Principal.WindowsIdentity]::GetCurrent().Name
$action = New-ScheduledTaskAction -Execute "powershell.exe" -Argument "-NoProfile -ExecutionPolicy Bypass -WindowStyle Hidden -File `"$launcher`""
$trigger = New-ScheduledTaskTrigger -AtLogOn -User $utente
$settings = New-ScheduledTaskSettingsSet -AllowStartIfOnBatteries -DontStopIfGoingOnBatteries -StartWhenAvailable -RestartCount 999 -RestartInterval (New-TimeSpan -Minutes 1) -ExecutionTimeLimit ([TimeSpan]::Zero) -MultipleInstances IgnoreNew
$principal = New-ScheduledTaskPrincipal -UserId $utente -LogonType Interactive -RunLevel Limited
Register-ScheduledTask -TaskName $TaskName -Action $action -Trigger $trigger -Settings $settings -Principal $principal -Force | Out-Null
Start-ScheduledTask -TaskName $TaskName

Write-Host "client nel PATH di questo utente:"
& $exe client

$errlog = Join-Path $logDir "worker.err.log"
$trovato = $false
for ($i = 0; $i -lt 25; $i++) {
    Start-Sleep -Seconds 1
    if (Test-Path -LiteralPath $errlog) {
        $righe = Get-Content -LiteralPath $errlog -Tail 50 -ErrorAction SilentlyContinue
        if ($righe -match "collegato al server") {
            $trovato = $true
            break
        }
    }
}

Write-Host "eseguibile: $exe"
Write-Host "credenziale: $credenziale"
Write-Host "log: $errlog"
Write-Host "attivita: $TaskName (parte all'accesso di $utente)"
if ($trovato) {
    Write-Host "verifica: il lavoratore e collegato al server. In XBot la macchina $Nome e Online."
    exit 0
}
Write-Host "verifica: nel log non c'e ancora 'collegato al server'. Leggi $errlog"
exit 1
