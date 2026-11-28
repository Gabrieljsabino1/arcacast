# ArcaCast — Arquitetura (v0.5)

Restrições do projeto: custo zero, nenhuma conta ou servidor próprio, grupo de Discord
(~10–15 pessoas em sala, até 2 transmitindo simultaneamente), Windows 10 2004+ / 11.

## Decisões Arquiteturais (ADRs)

### ADR-001 — Stack e Prévia Local Zero-Copy
- Tauri 2 (núcleo Rust com LTO) + UI React/TypeScript.
- Captura, conversão NV12, codificação, áudio e rede rodam nativamente em Rust.
- O WebView2 renderiza a UI e decodifica vídeo por hardware via **WebCodecs** — inclusive a
  **prévia local em 60 FPS de quem transmite**, alimentada diretamente pelos pacotes já saídos do
  `HwEncoder` via canal binário IPC (zero `Map(READ)` de textura 4K na CPU, com pausa automática
  ao ocultar a prévia ou minimizar para a bandeja).
- Miniaturas do seletor de janelas/telas usam downscale em GPU (`ID3D11VideoProcessor` → `480×270`)
  antes da leitura para RAM, copiando ~500 KB em vez de 8–33 MB.

### ADR-002 — Codecs Multi-Fabricante + Fallback Automático
- Encode via **Media Foundation** suportando **AMD AMF, NVIDIA NVENC e Intel QuickSync** (tentando
  `LowDelayVBR` → `PeakConstrainedVBR` → `UnconstrainedVBR` → `CBR` conforme o driver e injetando
  `MF_MT_MPEG_SEQUENCE_HEADER` quando necessário), com **fallback automático para o encoder H.264
  de software do Windows**.
- Negociação automática de codec na sala (`common_codecs`): se alguém sem decodificação AV1/HEVC
  entrar, o transmissor cai automaticamente para H.264 sem derrubar a live.
- **Watchdog do encoder:** camada que fica 2,5 s sem aceitar ou devolver quadros (ou que reporta
  `MEError`) é recriada na hora; travamentos repetidos caem para H.264 e depois para software.
- Fontes: `VideoSource` = Windows Graphics Capture (tela/janela) ou webcam (Media Foundation
  Source Reader → textura BGRA); as duas seguem o mesmo caminho NV12 → encoder.
- Camada `original` codificada sempre enquanto a transmissão existe (a prévia e a telemetria nunca
  congelam; com a tela parada a captura não entrega quadros e o custo é quase zero). Camada econômica
  (`480p30`, ~1,2 Mbps, sempre H.264) **sob demanda**, desligada 5 s depois do último espectador.
- Repasse obrigatório na árvore: cada espectador na original com caminho direto aceita até 2 filhos
  (`AUTO_RELAY_SLOTS`), dividindo o upload entre todos.
- Áudio: Opus 48 kHz estéreo, 128 kbps, frames de 20 ms, FEC in-band + supressão em silêncio (DTX)
  após 100 ms mudos + reconexão transparente quando o usuário troca o fone/saída padrão do Windows.

### ADR-003 — Salas Multi-Streamer P2P (`ALPN_ROOM`) + Blindagem CGNAT (`ALPN_MEDIA`)
- Identidade = chave ed25519 local (`EndpointId` do `iroh`).
- **Contatos e pedidos de amizade (`ALPN_CTRL`):** cada contato mantém uma conexão leve de presença.
  Quem disca para alguém que ainda não o adicionou recebe o fechamento `not a contact` (pedido
  entregue, aguardando); o outro lado vê o pedido e aceita adicionando de volta. Sem servidor: o
  pedido só chega com os dois apps abertos ao mesmo tempo.
- **Sala compartilhada estilo Discord (`arca-net::room`):** o anfitrião coordena lista de membros,
  política de entrada e até **2 transmissões simultâneas (`MAX_ROOM_STREAMS = 2`)**. O vídeo de
  cada streamer sai diretamente do PC dele (roteado pelo campo `origin` no `Control::Hello`), sem
  passar pelo anfitrião da sala.
- **Proteção dos Relays Públicos & Ponte Anti-CGNAT:** se após a janela de *hole punching* (3,2 s)
  a conexão não migrar para UDP direto, o envio de vídeo pelo relay público é bloqueado e o
  espectador é redirecionado automaticamente para outro participante da sala que alcance ambos em
  P2P direto.
- **Entrega sem Head-of-Line Blocking:** cada quadro vai num stream QUIC próprio (até 4 em paralelo,
  o mais antigo com prioridade) com prazo de `max(450 ms, 3 × RTT)` (teto 900 ms) e `SendStream::reset`
  quando atrasa. O receptor reordena com janela de `1,5 × RTT + 25 ms` (60–350 ms). Cooldown de
  keyframe de 1,2 s contra *Keyframe Storms*; troca `ORIGINAL ↔ 480p` via `Control::SetLayer` na
  mesma conexão.
- **ABR em dois níveis:** se só uma minoria dos espectadores congestiona, o host move apenas eles para
  480p (`Control::LayerChanged { auto: true }`, volta sozinho depois); se a maioria congestiona, reduz
  o bitrate da camada original (AIMD) para proteger o upload e o ping de quem transmite.
- **Protocolo versionado:** `PROTOCOL_VERSION = 4`; versões diferentes recusam a conexão pedindo
  atualização.

### ADR-004 — Indicador `AO VIVO` Sob Demanda
- Janela `overlay` criada apenas durante transmissões ativas e destruída ao encerrar (0 MB extras
  quando o app repousa na bandeja), excluída da captura via `WDA_EXCLUDEFROMCAPTURE`, com cálculo
  físico de escala DPI e zero IPC ocioso quando imóvel.
