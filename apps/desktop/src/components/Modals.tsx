// Janelas pequenas do fluxo de salas: criar sala (com senha opcional), digitar a senha para entrar
// e ver as novidades da versão.
import { useState } from 'react';
import type { Policy } from '../api';
import { Lock, Sparkle, X } from '../icons';
import { RELEASE_NOTES } from '../releaseNotes';

export const POLICY_OPTIONS: { id: Policy; t: string }[] = [
  { id: 'contacts', t: 'Contatos entram, outros pedem' },
  { id: 'ask', t: 'Todos pedem para entrar' },
  { id: 'open', t: 'Qualquer um com o código' },
];

/** Campo de senha com "mostrar". Vazio = sem senha. */
export function PasswordField({
  value, onChange, placeholder, autoFocus, onEnter,
}: {
  value: string;
  onChange: (v: string) => void;
  placeholder?: string;
  autoFocus?: boolean;
  onEnter?: () => void;
}) {
  const [show, setShow] = useState(false);
  return (
    <div className="row" style={{ gap: 6 }}>
      <input
        className="input grow"
        type={show ? 'text' : 'password'}
        maxLength={64}
        value={value}
        placeholder={placeholder ?? 'Sem senha'}
        autoFocus={autoFocus}
        autoComplete="new-password"
        onChange={(e) => onChange(e.target.value)}
        onKeyDown={(e) => e.key === 'Enter' && onEnter?.()}
      />
      <button type="button" className="btn sm ghost" onClick={() => setShow((s) => !s)}>{show ? 'Ocultar' : 'Mostrar'}</button>
    </div>
  );
}

export function CreateRoomModal({
  onCancel, onCreate,
}: {
  onCancel: () => void;
  onCreate: (policy: Policy, password: string) => Promise<void>;
}) {
  const [policy, setPolicy] = useState<Policy>('contacts');
  const [password, setPassword] = useState('');
  const [busy, setBusy] = useState(false);
  const create = async () => {
    setBusy(true);
    try { await onCreate(policy, password.trim()); } finally { setBusy(false); }
  };
  return (
    <div className="scrim" onMouseDown={(e) => e.target === e.currentTarget && onCancel()}>
      <div className="panel modal modal-anim">
        <div className="modal-head">
          <h2>Criar sala em grupo</h2>
          <button className="icon-btn" onClick={onCancel}><X /></button>
        </div>
        <div className="section">
          <div className="label">Quem pode entrar</div>
          <select className="input" value={policy} onChange={(e) => setPolicy(e.target.value as Policy)}>
            {POLICY_OPTIONS.map((o) => <option key={o.id} value={o.id}>{o.t}</option>)}
          </select>
        </div>
        <div className="section">
          <div className="label">Senha da sala (opcional)</div>
          <PasswordField value={password} onChange={setPassword} onEnter={() => void create()} />
          <div className="faint tiny">
            Com senha, só entra quem digitar a senha certa, e quem acerta entra direto. Dá para trocar ou tirar depois, na lateral da sala.
          </div>
        </div>
        <div className="section">
          <div className="row">
            <button className="btn ghost grow" onClick={onCancel}>Cancelar</button>
            <button className="btn primary grow" disabled={busy} onClick={() => void create()}>
              {password.trim() ? <><Lock /> Criar sala com senha</> : 'Criar sala'}
            </button>
          </div>
        </div>
      </div>
    </div>
  );
}

export function JoinPasswordModal({
  wrong, onCancel, onSubmit,
}: {
  wrong: boolean;
  onCancel: () => void;
  onSubmit: (password: string) => void;
}) {
  const [password, setPassword] = useState('');
  const submit = () => password.trim() && onSubmit(password.trim());
  return (
    <div className="scrim" onMouseDown={(e) => e.target === e.currentTarget && onCancel()}>
      <div className="panel modal modal-anim">
        <div className="modal-head">
          <Lock width={17} className="dim" />
          <h2>Esta sala tem senha</h2>
          <button className="icon-btn" onClick={onCancel}><X /></button>
        </div>
        <div className="section">
          {wrong
            ? <div className="small" style={{ color: 'var(--danger)' }}>Senha incorreta. Confira com quem criou a sala.</div>
            : <div className="dim small">Peça a senha para quem criou a sala.</div>}
          <PasswordField value={password} onChange={setPassword} placeholder="Senha da sala" autoFocus onEnter={submit} />
          <div className="row" style={{ marginTop: 4 }}>
            <button className="btn ghost grow" onClick={onCancel}>Cancelar</button>
            <button className="btn primary grow" disabled={!password.trim()} onClick={submit}>Entrar</button>
          </div>
        </div>
      </div>
    </div>
  );
}

export function NotesModal({ onClose }: { onClose: () => void }) {
  return (
    <div className="scrim" onMouseDown={(e) => e.target === e.currentTarget && onClose()}>
      <div className="panel modal modal-anim notes-modal">
        <div className="modal-head">
          <Sparkle width={17} className="dim" />
          <h2>Novidades do ArcaCast</h2>
          <button className="icon-btn" onClick={onClose}><X /></button>
        </div>
        <div className="notes-scroll">
          {RELEASE_NOTES.map((n, i) => (
            <div key={n.version} className="section">
              <div className="section-head">
                <div className="row" style={{ gap: 8 }}>
                  <span style={{ fontWeight: 600 }}>Versão {n.version}</span>
                  {i === 0 && <span className="chip accent">ATUAL</span>}
                </div>
                <span className="faint tiny">{n.date}</span>
              </div>
              <ul className="notes-list">
                {n.items.map((it) => <li key={it}>{it}</li>)}
              </ul>
            </div>
          ))}
        </div>
      </div>
    </div>
  );
}
