# M0 — Resultados dos spikes (2026-11-26)

Máquina de teste: Ryzen 5 7600X, Radeon RX 9070 XT (+ iGPU Radeon), Windows 11 26H2.
Todos os testes são reproduzíveis pelo CLI `arca` (`cargo build --release -p arca-cli`).

## 1. Áudio por processo (WASAPI Process Loopback) — APROVADO
Dois processos tocando tons diferentes (440 Hz e 1000 Hz), `tools/scripts/tone.ps1`:

| Captura                    | 440 Hz     | 1000 Hz    |
|----------------------------|------------|------------|
| só o processo A            | −22,1 dBFS | −110,6 dBFS (ausente) |
| A + B (mixer)              | −22,1 dBFS | −22,1 dBFS |
| tudo exceto A (`--exclude`)| −108,8 dBFS (ausente) | −22,1 dBFS |

```
arca audio list
arca audio record -a chrome -a 1234 -s 5 -o out/x.wav
arca audio record -a discord --exclude -s 5 -o out/x.wav
arca audio analyze out/x.wav -f 440 -f 1000
```
Observação: o agrupamento por "app raiz" sobe a árvore enquanto o executável do pai é o
mesmo (correto para Chrome/Discord). Processos iguais lançados um pelo outro (ex.: dois
`powershell.exe`) aparecem agrupados; a UI deve permitir expandir para PIDs individuais.

## 2. Captura WGC + encode por hardware (Media Foundation) — APROVADO
Janela de teste 1282x752 (`tools/scripts/test-pattern.ps1`), encoders AMD via MFT:

| Codec | Encoder         | Conversão NV12 p50 | Encode p50 / p95 | Frames perdidos |
|-------|-----------------|--------------------|------------------|-----------------|
| H.264 | AMDh264Encoder  | 0,07 ms            | 5,6 / 6,5 ms     | 0               |
| HEVC  | AMDh265Encoder  | 0,07 ms            | 5,0 / 16,7 ms    | 0               |
| AV1   | AMDav1Encoder   | 0,07 ms            | 7,2 / 18,8 ms    | 0–1             |

- Rate control: **LowDelayVBR**. Com CBR o encoder H.264 da AMD teve episódios
  intermitentes de p95 ≈ 30 ms com frames recusados, além de inserir NALs de filler.
- Zero cópia para a CPU: textura WGC → VideoProcessor (BGRA→NV12 BT.709, letterbox) → MFT.
- A fonte de teste em PowerShell só gera ~43 fps; o pacing (token bucket) foi validado por
  testes unitários (60→60, 144→60, 60→30).

## 3. Decode no WebCodecs (Chromium) — APROVADO
`tools/webcodecs-test` (servidor `node tools/webcodecs-test/serve.mjs`):
H.264, HEVC e AV1 → 100% dos frames decodificados, 0 erros, `prefer-hardware` suportado,
decode p50 ≈ 0,4 ms. Cores conferidas visualmente (laranja #FF5500 correto).

## 4. P2P com iroh — APROVADO localmente, PENDENTE em CGNAT real
```
arca net listen                # máquina A
arca net probe <ID-de-A>       # máquina B
```
Local: conexão só pelo ID (descoberta DNS n0) em 1,4 s, começa no relay público
(us-east, RTT ~500 ms) e migra para direto em seguida. Datagramas: RTT 0,2 ms, MTU útil
1414 bytes.

**Pendente:** teste entre duas redes residenciais diferentes (CGNAT). Precisa de uma
segunda pessoa rodando o comando acima.

Conclusão: o relay público fica longe do Brasil, então serve só para sinalização. Isso
confirma a ADR-003/004 (vídeo sempre direto; pares sem caminho direto recebem via outro
espectador).

# M1–M3 — Transmissão completa (2026-11-26)

## Ponta a ponta (CLI, mesma máquina)
`arca stream host` + `arca stream watch`: H.264 + Opus por P2P.
Latência captura→chegada do vídeo ≈ **8,6–9 ms** em regime (sem rede real no meio; numa rede
real soma-se RTT/2). Áudio: buffer de 20–30 ms, 0 perdas. O vídeo recebido decodifica 159/159
no WebCodecs.

## Árvore de redistribuição
Host com `--max-direct 1`, V1 com `--relay-slots 2`, V2 e V3 entrando depois:
o host redireciona V2/V3 para V1; os dois recebem "via espectador" com a mesma latência
(~9 ms) e o vídeo repassado decodifica 709/709.

## App (Tauri), três instâncias com identidades de teste, controladas via CDP
- Presença: o espectador vê o host Online → AO VIVO (com título) após adicionar contato mútuo.
- Clique em **Assistir** no contato → Theater exibe o vídeo, HUD `P2P • 752p43 • 4.4 Mbps • H264 HW`.
- Árvore no app: host com 1 vaga direta; V2 entra por código e recebe via V1 (`P2P ↳ESPECTADOR`).
- Bug encontrado e corrigido: duas chamadas `watch` concorrentes (React StrictMode em dev)
  podiam guardar a sessão já substituída → contador de geração no backend + canais antigos
  ignorados na UI.

# v0.2 — Sala, qualidade ao vivo, miniaturas, indicador (2026-11-27)

Validado com o CLI (`arca stream host --ask` + 4 espectadores) e com duas instâncias do app via CDP:
- **Sala**: aprovação (o espectador vê "Pedido enviado"; o host aceita no painel ou no indicador),
  recusa, remoção (e bloqueio de reentrada na mesma transmissão). Repassadores só aceitam quem o host
  aprovou (a lista de autorizados desce pela árvore em `Roster`); a lista da sala sobe (`Subtree`).
- **Qualidade ao vivo**: host trocou 1080p60 → 720p30 e o espectador reconfigurou sozinho
  (752p → 720p) sem reconectar. Troca de fonte (outra janela) com a transmissão no ar também ok.
- **Camada econômica**: espectador escolheu 480p → recebe 818×480 a ~1,2 Mbps (original: ~5 Mbps);
  o host só codifica essa camada enquanto alguém a usa.
- **Indicador**: centralizado no topo da janela transmitida (conferido por coordenadas), aparece só
  com ela em primeiro plano, excluído da captura (`WDA_EXCLUDEFROMCAPTURE`).
- **UI**: nenhuma rolagem horizontal nem botão cortado em 1180×740 e 960×600 (medido no DOM).

## Ainda não validado
- Travessia de CGNAT entre duas redes residenciais reais (precisa de uma segunda pessoa).
- Controle de taxa por atraso (hoje: bitrate fixo + descarte até keyframe quando a fila de um
  espectador enche). Precisa de teste com upload residencial real.
- Encoder em GPUs NVIDIA/Intel (testado só com AMD RX 9070 XT); fallback de software não implementado.
- Ícone/indicador da bandeja e PiP: implementados, não conferidos visualmente.
