// Indicador discreto que fica preso ao topo da janela/tela transmitida (janela "overlay").
// Nunca aparece para quem assiste (a janela é excluída da captura no Windows).
import { useEffect, useRef, useState } from 'react';
import { listen } from '@tauri-apps/api/event';
import { api, type JoinRequest } from '../api';
import { Avatar } from '../components/bits';
import { isTauri } from '../mock';

interface OverlayState { viewers: number; names: string[]; pending: JoinRequest[] }

export function Overlay() {
  const [st, setSt] = useState<OverlayState>({ viewers: 0, names: [], pending: [] });
  const [flash, setFlash] = useState<string | null>(null);
  const [expanded, setExpanded] = useState(true);
  const timer = useRef(0);

  // Expande por alguns segundos e depois vira só um ponto + contador.
  const wake = (msg: string | null) => {
    setFlash(msg);
    setExpanded(true);
    clearTimeout(timer.current);
    timer.current = window.setTimeout(() => { setExpanded(false); setFlash(null); }, 4500);
  };

  useEffect(() => {
    document.documentElement.classList.add('overlay');
    document.title = 'ArcaCast overlay';
    wake(null);
    if (!isTauri) {
      // Pré-visualização no navegador: #overlay (indicador) ou #overlay-req (pedido de entrada).
      setSt({ viewers: 3, names: [], pending: location.hash === '#overlay-req' ? [{ id: 'x', name: 'Babi', color: '#C792EA' }] : [] });
      return;
    }
    const un1 = listen<OverlayState>('overlay-state', (e) => setSt(e.payload));
    const un2 = listen<{ type: string; name?: string }>('room', (e) => {
      const { type, name } = e.payload;
      if (type === 'joined') wake(`${name} entrou`);
      else if (type === 'left') wake(`${name} saiu`);
    });
    return () => { un1.then((f) => f()); un2.then((f) => f()); };
  }, []);

  const req = st.pending[0];
  if (req) {
    return (
      <div className="ov">
        <div className="ov-card">
          <Avatar nick={req.name} color={req.color} size={30} />
          <div className="grow">
            <div className="ellipsis" style={{ fontWeight: 600 }}>{req.name}</div>
            <div className="dim tiny">quer assistir{st.pending.length > 1 ? ` · +${st.pending.length - 1}` : ''}</div>
          </div>
          <button className="btn sm ghost" onClick={() => api.respondJoin(req.id, false)}>Recusar</button>
          <button className="btn sm primary" onClick={() => api.respondJoin(req.id, true)}>Aceitar</button>
        </div>
      </div>
    );
  }

  return (
    <div className="ov">
      <div className={`ov-pill ${expanded ? '' : 'compact'}`} title="Você está transmitindo esta janela">
        <span className="dot" />
        {expanded ? (
          <>
            <span>AO VIVO</span>
            <span className="msg">{flash ?? (st.viewers ? `${st.viewers} assistindo` : 'ninguém assistindo ainda')}</span>
          </>
        ) : (
          <span>{st.viewers}</span>
        )}
      </div>
    </div>
  );
}
