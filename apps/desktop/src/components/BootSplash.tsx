// Abertura do app (~3,3 s). Só CSS (transform/opacity/stroke): roda na GPU e não bloqueia o boot,
// que continua carregando por trás. A barra de título fica visível para arrastar/fechar a janela.
//
// Linha do tempo (ms):
//    0  grade de pontos + varredura de "scanner"
//  150  o "A" é desenhado em traço e preenchido, a barra horizontal desliza
// 1100  o ponto laranja cai e quica, depois emite o pulso
// 1250  "ARCACAST" letra por letra; nós P2P se conectam ao emblema e trocam pacotes
// 2200  status "PRONTO", barra segmentada completa
// 2650  íris abre a partir do emblema revelando o Hub (App tira o splash em BOOT_TOTAL_MS)

export const BOOT_REVEAL_MS = 2650;
export const BOOT_TOTAL_MS = 3300;

// Nós (amigos) numa órbita elíptica em volta do emblema.
const NODES = [200, 340, 20, 160, 270, 90].map((deg, i) => {
  const a = (deg * Math.PI) / 180;
  return { x: Math.round(Math.cos(a) * 176), y: Math.round(Math.sin(a) * 70), i };
});

const WORD = 'ARCACAST';
const SEGMENTS = 14;

export function BootSplash() {
  return (
    <div className="boot-splash" aria-hidden="true">
      <div className="boot-grid" />
      <div className="boot-scan" />
      <div className="boot-vignette" />

      <div className="boot-stage">
        <svg className="boot-mesh" viewBox="-200 -100 400 200" width="400" height="200">
          {NODES.map((n) => (
            <line key={`l${n.i}`} className="mesh-line" x1={0} y1={0} x2={n.x} y2={n.y} pathLength={1}
              style={{ animationDelay: `${1300 + n.i * 70}ms` }} />
          ))}
          {NODES.map((n) => (
            <circle key={`p${n.i}`} className={`mesh-packet ${n.i % 2 ? 'out' : 'in'}`} r={2.6}
              style={{ ['--dx' as string]: `${n.x}px`, ['--dy' as string]: `${n.y}px`, animationDelay: `${1850 + n.i * 90}ms` }} />
          ))}
          {NODES.map((n) => (
            <g key={`n${n.i}`} transform={`translate(${n.x} ${n.y})`}>
              <circle className="mesh-node-halo" r={9} style={{ animationDelay: `${1700 + n.i * 70}ms` }} />
              <circle className="mesh-node" r={4} style={{ animationDelay: `${1650 + n.i * 70}ms` }} />
            </g>
          ))}
        </svg>

        <div className="boot-rings">
          <div className="boot-ring r1" />
          <div className="boot-ring r2" />
          <div className="boot-ring r3" />
        </div>

        <svg className="boot-logo" viewBox="0 0 512 512" width="92" height="92">
          <path className="logo-a" d="M256 104 L400 392 H340 L256 214 L172 392 H112 Z" pathLength={1} />
          <rect className="logo-bar" x="176" y="322" width="160" height="34" rx="6" />
          <circle className="logo-dot-flash" cx="398" cy="128" r="40" />
          <circle className="logo-dot" cx="398" cy="128" r="40" />
        </svg>
      </div>

      <div className="boot-wordmark">
        {WORD.split('').map((ch, i) => (
          <span key={i} style={{ animationDelay: `${1250 + i * 55}ms` }}>{ch}</span>
        ))}
      </div>
      <div className="boot-sub">Tela e áudio em grupo · P2P</div>

      <div className="boot-status">
        <div className="boot-segments">
          {Array.from({ length: SEGMENTS }, (_, i) => (
            <i key={i} style={{ animationDelay: `${380 + i * 140}ms` }} />
          ))}
        </div>
        <div className="boot-ticker">
          <span className="t1">INICIANDO NÓ P2P</span>
          <span className="t2">ENCODER DE HARDWARE</span>
          <span className="t3">PRONTO</span>
        </div>
      </div>
    </div>
  );
}
