// Janela separada (PiP) de uma transmissão da sala: dá para arrastar cada tela para um monitor.
import { useEffect, useState } from 'react';
import { getCurrentWindow } from '@tauri-apps/api/window';
import type { RoomStream } from '../api';
import { isTauri } from '../mock';
import { dragWindow } from '../windowDrag';
import { RemoteStreamTile } from './Room';

const IDLE_MS = 2600;

function streamFromHash(): RoomStream {
  const q = new URLSearchParams(location.hash.replace(/^#pip&?/, ''));
  return {
    streamerId: q.get('id') ?? 'pip',
    streamerCode: q.get('code') ?? '',
    streamerName: q.get('name') ?? 'Transmissão',
    streamerColor: q.get('color') ?? '#FF5500',
    title: q.get('title') ?? '',
    codec: 'H264',
    width: 0,
    height: 0,
    fps: 0,
    hasAudio: true,
    viewers: 0,
  };
}

export function PipWindow() {
  const [stream] = useState(streamFromHash);
  const [hideUi, setHideUi] = useState(false);

  useEffect(() => {
    document.title = `${stream.streamerName} · ArcaCast`;
    let timer = 0;
    const wake = () => {
      setHideUi(false);
      clearTimeout(timer);
      timer = window.setTimeout(() => setHideUi(true), IDLE_MS);
    };
    wake();
    window.addEventListener('mousemove', wake);
    return () => { clearTimeout(timer); window.removeEventListener('mousemove', wake); };
  }, [stream.streamerName]);

  const close = () => {
    if (isTauri) void getCurrentWindow().close();
  };

  return (
    <div className={`pip-window room-view is-pip ${hideUi ? 'hide-ui' : ''}`} onMouseDown={dragWindow}>
      <RemoteStreamTile stream={stream} focused={false} canFocus={false} onFocus={() => {}} inPip onClosePip={close} />
    </div>
  );
}
