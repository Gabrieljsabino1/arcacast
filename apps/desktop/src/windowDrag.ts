// Arrastar janelas sem barra de título (PiP): segurar o clique em cima do vídeo move a janela.
import type { MouseEvent } from 'react';
import { getCurrentWindow } from '@tauri-apps/api/window';
import { isTauri } from './mock';

const INTERACTIVE = 'button, input, select, a, .menu, .tile-controls, .tile-banner, .no-drag';

export function dragWindow(e: MouseEvent) {
  if (e.button !== 0 || !isTauri) return;
  if ((e.target as HTMLElement).closest(INTERACTIVE)) return;
  e.preventDefault();
  void getCurrentWindow().startDragging();
}

/** Rótulo da janela PiP de uma transmissão (só letras, números e hífen são aceitos pelo Tauri). */
export function pipLabel(code: string) {
  return `pip-${code.replace(/[^a-zA-Z0-9]/g, '').slice(-40)}`;
}
