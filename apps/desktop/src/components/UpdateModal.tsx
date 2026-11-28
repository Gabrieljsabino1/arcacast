// Atualização vinda do GitHub: contagem regressiva (modo automático), progresso e erros.
import { useEffect, useRef, useState } from 'react';
import { api, type UpdateInfo } from '../api';
import { Refresh, X } from '../icons';

const COUNTDOWN_S = 8;

export function UpdateModal({
  info,
  auto,
  onLater,
}: {
  info: UpdateInfo;
  /** Abriu sozinho (atualização automática): instala ao fim da contagem. */
  auto: boolean;
  onLater: () => void;
}) {
  const [phase, setPhase] = useState<'ask' | 'installing' | 'error'>('ask');
  const [secs, setSecs] = useState(COUNTDOWN_S);
  const [pct, setPct] = useState(0);
  const [stage, setStage] = useState('Baixando…');
  const [error, setError] = useState('');
  const started = useRef(false);

  const install = async () => {
    if (started.current) return;
    started.current = true;
    setPhase('installing');
    try {
      await api.installUpdate((e) => {
        if (e.kind === 'progress') {
          setStage('Baixando…');
          setPct(e.total ? (e.downloaded / e.total) * 100 : 0);
        } else if (e.kind === 'verifying') {
          setStage('Conferindo assinatura e SHA-256…');
          setPct(100);
        } else if (e.kind === 'installing') {
          setStage('Instalando… o ArcaCast reabre sozinho.');
          setPct(100);
        }
      });
    } catch (e) {
      started.current = false;
      setError(String(e));
      setPhase('error');
    }
  };

  useEffect(() => {
    if (!auto || phase !== 'ask') return;
    if (secs <= 0) {
      void install();
      return;
    }
    const t = window.setTimeout(() => setSecs((s) => s - 1), 1000);
    return () => clearTimeout(t);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [auto, phase, secs]);

  return (
    <div className="scrim">
      <div className="panel modal modal-anim">
        <div className="modal-head">
          <Refresh width={17} className="dim" />
          <h2>ArcaCast {info.version} disponível</h2>
          {phase !== 'installing' && <button className="icon-btn" title="Depois" onClick={onLater}><X /></button>}
        </div>
        <div className="section">
          {phase === 'ask' && (
            <>
              <div className="dim small" style={{ lineHeight: 1.55 }}>
                Você está na versão {info.currentVersion}. A atualização vem do GitHub oficial do ArcaCast e só é instalada
                se a assinatura digital e o SHA-256 conferirem. Seus contatos e ajustes continuam.
              </div>
              {info.notes && <div className="update-notes small">{info.notes}</div>}
              <div className="row" style={{ marginTop: 6 }}>
                <button className="btn ghost grow" onClick={onLater}>Depois</button>
                <button className="btn primary grow" onClick={() => void install()}>
                  {auto ? `Atualizar agora (${secs})` : 'Atualizar agora'}
                </button>
              </div>
            </>
          )}
          {phase === 'installing' && (
            <>
              <div className="small">{stage}</div>
              <div className="update-progress"><div style={{ width: `${Math.max(4, pct)}%` }} /></div>
            </>
          )}
          {phase === 'error' && (
            <>
              <div className="small" style={{ color: 'var(--danger)', whiteSpace: 'pre-wrap' }}>{error}</div>
              <div className="row" style={{ marginTop: 6 }}>
                <button className="btn ghost grow" onClick={onLater}>Fechar</button>
                <button className="btn primary grow" onClick={() => void install()}>Tentar de novo</button>
              </div>
            </>
          )}
        </div>
      </div>
    </div>
  );
}
