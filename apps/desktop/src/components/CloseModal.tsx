import { useState } from 'react';
import { api } from '../api';
import { Check, LogOut, X } from '../icons';

export function CloseModal({
  inRoom,
  live,
  onCancel,
}: {
  inRoom: boolean;
  live: boolean;
  onCancel: () => void;
}) {
  const [remember, setRemember] = useState(false);

  const minimizeToTray = async () => {
    if (remember) await api.setCloseAction('tray').catch(() => {});
    onCancel();
    await api.hideToTray();
  };

  const quitAll = async () => {
    if (remember) await api.setCloseAction('quit').catch(() => {});
    await api.quit();
  };

  return (
    <div className="scrim" onMouseDown={(e) => e.target === e.currentTarget && onCancel()}>
      <div className="panel modal modal-anim">
        <div className="modal-head">
          <h2>Como deseja fechar o ArcaCast?</h2>
          <button className="icon-btn" onClick={onCancel}><X /></button>
        </div>

        <div className="section">
          <div className="dim small" style={{ lineHeight: 1.55 }}>
            {live
              ? 'Você está transmitindo sua tela agora! Se minimizar para os ícones ocultos do Windows, sua transmissão continuará ativa sem interrupção.'
              : inRoom
                ? 'Você está em uma sala ativa. Se minimizar para os ícones ocultos, continuará conectado com seus amigos.'
                : 'Se minimizar para os ícones ocultos da bandeja, seus contatos continuarão vendo você Online e clicando novamente no ícone o ArcaCast reabre na hora.'}
          </div>

          <div className="option" style={{ margin: '2px -6px 0' }} onClick={() => setRemember((r) => !r)}>
            <div className={`check ${remember ? 'on' : ''}`}>{remember && <Check />}</div>
            <div>
              <div className="t">Lembrar minha escolha</div>
              <div className="faint tiny">Você pode mudar essa preferência quando quiser em Ajustes.</div>
            </div>
          </div>

          <div className="col" style={{ gap: 8, marginTop: 6 }}>
            <button className="btn primary lg block" onClick={() => void minimizeToTray()}>
              Minimizar nos ícones ocultos (bandeja)
            </button>
            <button className="btn danger block" onClick={() => void quitAll()}>
              <LogOut /> Fechar tudo e desconectar
            </button>
          </div>
        </div>
      </div>
    </div>
  );
}
