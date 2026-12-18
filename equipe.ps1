# equipe.ps1 - executor da equipe de IAs deste repositorio (Dub).
#
# Uso, dentro da pasta do projeto (deixe a janela aberta):
#   powershell -ExecutionPolicy Bypass -File .\equipe.ps1
#
# O Claude grava tarefas em equipe\entrada. O sufixo do arquivo decide a acao.
# Sao so estas cinco acoes fixas; nada do conteudo da tarefa vira comando:
#
#   <nome>.codex.md           Codex (ChatGPT), somente leitura: revisao
#   <nome>.codex-escreve.md   Codex com escrita restrita a esta pasta
#   <nome>.gemini.md          Gemini (Antigravity, agy), somente leitura
#   <nome>.gemini-escreve.md  Gemini com escrita nesta pasta
#   <nome>.sync.md            git pull --ff-only: traz o main publicado
#
# Tarefa de escrita: o executor atualiza o main, cria a branch local
# equipe/<nome>, deixa o agente trabalhar, faz o commit na branch e grava as
# mudancas em equipe\respostas\<nome>.patch. Depois volta para o main.
# NUNCA faz push: o Claude, lider tecnico, le o patch, compila e testa no
# ambiente dele e so entao publica no main. Esta maquina nao compila Rust.
#
# Resposta em equipe\respostas\<nome>.md, log em <nome>.log e um marcador
# <nome>.done ou <nome>.falhou.

param([switch]$Uma)

$ErrorActionPreference = 'Continue'
[Console]::OutputEncoding = [Text.Encoding]::UTF8
$OutputEncoding = [Text.Encoding]::UTF8

$raiz    = $PSScriptRoot
$entrada = Join-Path $raiz 'equipe\entrada'
$resp    = Join-Path $raiz 'equipe\respostas'
$feito   = Join-Path $raiz 'equipe\feito'
$vivo    = Join-Path $raiz 'equipe\executor.txt'
New-Item -ItemType Directory -Force $entrada, $resp, $feito | Out-Null
Set-Location $raiz

function Hora { Get-Date -Format HH:mm:ss }

function Rodar-Sync($saida) {
    $out = @()
    $out += "antes: " + ((& git log --oneline -1 2>&1 | Out-String).Trim())
    $out += (& git pull --ff-only origin main 2>&1 | ForEach-Object { "$_" })
    $codigo = $LASTEXITCODE
    $out += "depois: " + ((& git log --oneline -1 2>&1 | Out-String).Trim())
    $out += '--- git status'
    $out += (& git status --short 2>&1 | ForEach-Object { "$_" })
    $out += "RESULTADO-DO-SYNC exit=$codigo"
    $out | Out-File -Encoding utf8 $saida
    return $codigo
}

# Prepara a branch de uma tarefa de escrita a partir do main atualizado.
function Abrir-Branch($nome, $log) {
    $b = "equipe/$nome"
    $out = @()
    $out += (& git checkout main 2>&1 | ForEach-Object { "$_" })
    $out += (& git pull --ff-only origin main 2>&1 | ForEach-Object { "$_" })
    $out += (& git checkout -B $b 2>&1 | ForEach-Object { "$_" })
    $codigo = $LASTEXITCODE
    $out | Out-File -Encoding utf8 $log
    return $codigo
}

# Guarda o trabalho do agente na branch, gera o patch e volta para o main.
function Fechar-Branch($nome, $patch, $log) {
    $out = @('--- fechando a branch')
    $out += (& git add -A 2>&1 | ForEach-Object { "$_" })
    $out += (& git commit -m "equipe: $nome" 2>&1 | ForEach-Object { "$_" })
    # Sem commit novo (o agente nao mudou nada) o patch sai vazio.
    & git format-patch main --stdout 2>> $log | Out-File -Encoding utf8 $patch
    $out += '--- arquivos alterados'
    $out += (& git diff --stat main HEAD 2>&1 | ForEach-Object { "$_" })
    $out += (& git checkout main 2>&1 | ForEach-Object { "$_" })
    $out | Out-File -Encoding utf8 -Append $log
}

Write-Host "Equipe do Dub (v2) pronta em $raiz"
Write-Host "Aguardando tarefas em equipe\entrada. Ctrl+C para parar."

while ($true) {
    "vivo $(Get-Date -Format o)" | Out-File -Encoding ascii $vivo
    $tarefas = Get-ChildItem $entrada -Filter *.md | Sort-Object Name
    foreach ($t in $tarefas) {
        $nome  = $t.BaseName
        $saida = Join-Path $resp "$nome.md"
        $log   = Join-Path $resp "$nome.log"
        $rel   = "equipe/entrada/$($t.Name)"
        $patch = Join-Path $resp "$nome.patch"
        $escreve = ($nome -like '*-escreve')
        $regra = if ($escreve) { "Voce pode alterar arquivos desta pasta para cumprir a tarefa; nao faca commit nem push." } else { "Nao altere nenhum arquivo." }
        $pedido = "Leia AGENTS.md e CONTEXTO.md. Depois leia $rel e faca exatamente o que esse arquivo pede. $regra Responda em portugues."
        Remove-Item (Join-Path $resp "$nome.done"), (Join-Path $resp "$nome.falhou") -ErrorAction SilentlyContinue
        $codigo = 0

        Write-Host ("[{0}] Rodando {1} ..." -f (Hora), $t.Name)

        if ($escreve) {
            $codigo = Abrir-Branch $nome $log
            if ($codigo -eq 0) {
                if ($nome -like '*.codex-escreve') {
                    codex exec --skip-git-repo-check --sandbox workspace-write -c model_reasoning_effort=medium -o $saida $pedido 2>&1 |
                        ForEach-Object { "$_" } | Out-File -Encoding utf8 -Append $log
                }
                else {
                    agy -p $pedido 2>> $log | Out-File -Encoding utf8 $saida
                }
                Fechar-Branch $nome $patch $log
            }
        }
        elseif ($nome -like '*.codex') {
            codex exec --skip-git-repo-check -c model_reasoning_effort=medium -o $saida $pedido 2>&1 |
                ForEach-Object { "$_" } | Out-File -Encoding utf8 $log
        }
        elseif ($nome -like '*.gemini') {
            agy -p $pedido 2> $log | Out-File -Encoding utf8 $saida
        }
        elseif ($nome -like '*.sync') {
            $codigo = Rodar-Sync $saida
        }
        else {
            "Sufixo desconhecido" | Out-File -Encoding utf8 $log
            $codigo = 1
        }

        # A tarefa sai da entrada antes de conferir o resultado: uma tarefa
        # que falha nao roda em laco.
        Move-Item $t.FullName (Join-Path $feito $t.Name) -Force
        $vazia = (-not (Test-Path $saida)) -or ((Get-Item $saida).Length -eq 0)
        if ($vazia -or $codigo -ne 0) {
            "falhou exit=$codigo" | Out-File -Encoding ascii (Join-Path $resp "$nome.falhou")
            Write-Host ("[{0}] FALHOU: {1}" -f (Hora), $t.Name) -ForegroundColor Yellow
        }
        else {
            "ok" | Out-File -Encoding ascii (Join-Path $resp "$nome.done")
            Write-Host ("[{0}] Concluido: {1}" -f (Hora), $t.Name)
        }
        "vivo $(Get-Date -Format o)" | Out-File -Encoding ascii $vivo
    }
    if ($Uma) { break }
    Start-Sleep -Seconds 5
}
