# ArcaCast

Compartilhamento de tela + áudio granular por aplicativo em **salas P2P em grupo**, feito para substituir o screen share do Discord com latência mínima, sem servidor pago, sem cadastro e sem custo. Windows 10 2004+ / 11.

## Destaques
- **Salas em grupo (estilo Discord):** crie uma sala ou comece a transmitir direto; qualquer participante pode puxar a transmissão a qualquer momento, com **até 2 transmissões simultâneas** (lado a lado ou em foco).
- **Tela, janela ou webcam:** transmita um monitor, uma janela ou a câmera. Cada tela da sala pode ir para uma **janela separada** (PiP) e ser arrastada para outro monitor.
- **Prévia em tempo real de quem transmite:** decodificada pela GPU via WebCodecs, sem copiar a tela para a CPU; dá para ocultar e ela pausa sozinha quando o app vai para a bandeja.
- **Áudio isolado por aplicativo:** WASAPI Process Loopback (`Escolher apps` ou `Tudo menos Discord`), supressão em silêncio e reconexão automática se você trocar de fone durante a live.
- **Rede P2P pensada para CGNAT brasileiro:** hole punching via `iroh` (QUIC); vídeo nunca passa pelos relays públicos. Quem assiste repassa a tela para até 2 amigos (árvore), o que divide o upload entre todos em vez de pesar só em quem transmite.
- **Qualidade que se adapta:** quem assiste escolhe `ORIGINAL` ou `480p` na hora; se a conexão de alguém não aguenta, só essa pessoa cai para 480p (e volta sozinha), sem piorar a imagem dos outros.
- **GPUs AMD, NVIDIA e Intel:** encoder de hardware com fallback para H.264 por software e negociação automática de codec (AV1/HEVC → H.264) conforme quem está na sala.

## Como usar
1. Baixe `ArcaCast_x.y.z_x64-setup.exe` em [Releases](https://github.com/consolelogkyo/arcacast/releases/latest) e instale (não precisa de administrador). Depois disso o ArcaCast se atualiza sozinho pelo GitHub, sempre fora de uma sala; dá para mudar para "Só avisar" em Ajustes.
2. Copie **Seu código** (`ARCA-…`) e mande no Discord. Quem receber cola em **Adicionar amigo**, o que te envia um pedido; você aceita em **Pedidos de amizade** e os dois passam a se ver.
3. Clique em **Transmitir tela** ou **Criar sala em grupo**. Seus contatos veem você como **AO VIVO** ou **NA SALA** e entram com 1 clique (você aceita ou recusa, como numa call).
4. Dentro da sala:
   - Até **2 pessoas** transmitem ao mesmo tempo (**lado a lado** ou duplo clique para focar uma).
   - **Parar minha tela** encerra só o seu vídeo e mantém você na sala; **Sair** desconecta.
   - Quem assiste alterna entre **ORIGINAL** e **480p** sem reconectar.
   - **Abrir em janela separada** leva uma tela para outro monitor; feche a janela para ela voltar.

## Limitações conhecidas
- Dois amigos ambos atrás de CGNAT estrito, sem um terceiro participante com caminho direto, não recebem vídeo (por decisão de projeto, o vídeo não passa pelos relays públicos). A sala mostra um aviso nesse caso.
- Testado em GPU AMD; NVIDIA e Intel ainda não foram validadas em hardware real.
- A webcam ainda não foi testada com uma câmera real.
- Se algo não funcionar, use **Ajustes → Copiar diagnóstico** e mande o texto para quem cuida do app.
- O pedido de amizade só chega quando os dois estão com o ArcaCast aberto ao mesmo tempo (não há servidor guardando o pedido).

## Desenvolvimento e build

```powershell
cd apps/desktop
npm install
npx tauri dev      # modo desenvolvimento
npx tauri build    # instalador NSIS em target/release/bundle/nsis/
```

- Testes: `cargo test --workspace` e `npx tsc --noEmit` (em `apps/desktop`).
- Arquitetura: [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md) · Histórico: [docs/CHANGELOG.md](docs/CHANGELOG.md) · Decisões e invariantes: [CLAUDE.md](CLAUDE.md).
