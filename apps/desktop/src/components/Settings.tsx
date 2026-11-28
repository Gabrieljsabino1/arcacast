import { useEffect, useState } from 'react';
import { api, type AppInfo, type CloseAction } from '../api';
import { sfx } from '../sfx';
import { probeSupportedCodecs } from '../player';
import { Folder, Mute, Refresh, Volume, X } from '../icons';

export function Settings({
  info, autoUpdate, onAutoUpdate, onCheckUpdate, onClose,
}: {
  info: AppInfo;
  autoUpdate: boolean;
  onAutoUpdate: (v: boolean) => void;
  onCheckUpdate: () => Promise<void>;
  onClose: () => void;
}) {
  const [checking, setChecking] = useState(false);
  const [diag, setDiag] = useState<'idle' | 'busy' | 'copied' | 'error'>('idle');

  const copyDiagnostics = async () => {
    setDiag('busy');
    try {
      const ui = [
        `Decodificação no WebView: ${(await probeSupportedCodecs()).join(', ')}`,
        `Navegador: ${navigator.userAgent}`,
      ].join('\n');
      await navigator.clipboard.writeText(await api.diagnostics(ui));
      setDiag('copied');
    } catch {
      setDiag('error');
    }
    window.setTimeout(() => setDiag('idle'), 3000);
  };
  const [closeAction, setCloseAction] = useState<CloseAction | null>(null);
  const [soundOn, setSoundOn] = useState(() => sfx.isEnabled());
  const [soundVol, setSoundVol] = useState(() => sfx.getVolume());

  useEffect(() => {
    api.getCloseAction().then(setCloseAction).catch(() => setCloseAction('ask'));
  }, []);

  return (
    <div className="scrim" onMouseDown={(e) => e.target === e.currentTarget && onClose()}>
      <div className="panel modal modal-anim">
        <div className="modal-head">
          <h2>Ajustes</h2>
          <button className="icon-btn" onClick={onClose}><X /></button>
        </div>

        <div className="section">
          <div className="section-head">
            <div className="label">Sons do aplicativo</div>
            <button className="btn sm ghost" onClick={() => sfx.roomJoin()}>Testar som</button>
          </div>
          <div className="row" style={{ gap: 10 }}>
            <button
              className="icon-btn sm"
              title={soundOn ? 'Desativar sons' : 'Ativar sons'}
              onClick={() => { const next = !soundOn; setSoundOn(next); sfx.setEnabled(next); }}
            >
              {soundOn ? <Volume /> : <Mute />}
            </button>
            <input
              type="range"
              min={0}
              max={120}
              disabled={!soundOn}
              value={Math.round(soundVol * 100)}
              onChange={(e) => { const v = Number(e.target.value) / 100; setSoundVol(v); sfx.setVolume(v); }}
            />
            <span className="mono dim tiny" style={{ width: 38, textAlign: 'right' }}>
              {soundOn ? `${Math.round(soundVol * 100)}%` : 'OFF'}
            </span>
          </div>
        </div>

        <div className="section">
          <div className="label">Ao clicar no botão fechar (×)</div>
          {closeAction !== null && (
            <div className="seg full">
              {([
                ['ask', 'Perguntar sempre'],
                ['tray', 'Ícones ocultos'],
                ['quit', 'Fechar tudo'],
              ] as [CloseAction, string][]).map(([id, label]) => (
                <button
                  key={id}
                  className={closeAction === id ? 'on' : ''}
                  onClick={() => { setCloseAction(id); void api.setCloseAction(id); }}
                >
                  {label}
                </button>
              ))}
            </div>
          )}
        </div>

        <div className="section">
          <div className="section-head">
            <div className="label">Atualizações</div>
            <button className="btn sm ghost" disabled={checking}
              onClick={async () => { setChecking(true); await onCheckUpdate(); setChecking(false); }}>
              <Refresh /> {checking ? 'Procurando…' : 'Procurar agora'}
            </button>
          </div>
          <div className="seg full">
            <button className={autoUpdate ? 'on' : ''} onClick={() => onAutoUpdate(true)}>Atualizar sozinho</button>
            <button className={!autoUpdate ? 'on' : ''} onClick={() => onAutoUpdate(false)}>Só avisar</button>
          </div>
          <div className="faint tiny">
            As versões novas vêm do GitHub oficial e só são instaladas se a assinatura digital e o SHA-256 conferirem.
            Nunca atualiza no meio de uma sala.
          </div>
        </div>

        <div className="section">
          <div className="label">Algo não funcionou?</div>
          <div className="faint tiny">
            Copia um relatório (versão, placa de vídeo, driver, encoders e o log recente) para você colar no Discord.
            Não inclui seu código, o título das janelas nem o que aparece na sua tela.
          </div>
          <div className="row">
            <button className="btn sm" disabled={diag === 'busy'} onClick={() => void copyDiagnostics()}>
              {diag === 'copied' ? 'Copiado!' : diag === 'error' ? 'Não consegui copiar' : diag === 'busy' ? 'Gerando…' : 'Copiar diagnóstico'}
            </button>
          </div>
        </div>

        <div className="section">
          <div className="section-head">
            <div className="label">Logs</div>
            <button className="btn sm" onClick={() => void api.openLogs()}><Folder /> Abrir pasta de logs</button>
          </div>
          <div className="mono faint tiny ellipsis" title="%APPDATA%\ArcaCast\logs">%APPDATA%\ArcaCast\logs</div>
        </div>

        <div className="section">
          <div className="label">Sobre</div>
          <div className="dim small">ArcaCast v{info.version}. Conexão direta entre os PCs (P2P), sem servidor e sem conta.</div>
          <div className="mono faint tiny ellipsis" title={info.id}>ID {info.id}</div>
          <div className="row">
            <button className="btn sm danger" onClick={() => void api.quit()}>Encerrar ArcaCast agora</button>
          </div>
        </div>
      </div>
    </div>
  );
}
