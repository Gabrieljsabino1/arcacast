// Ícones vetoriais de perfil de usuário (sincronizados via P2P dentro do token de cor, ex.: "#FF5500:astronaut", sem precisar de servidor).
import { useId, type ReactNode } from 'react';

export type AvatarIconId =
  | 'letter'
  | 'astronaut'
  | 'star'
  | 'bolt'
  | 'gamepad'
  | 'crown'
  | 'ghost'
  | 'cat'
  | 'flame'
  | 'planet'
  | 'headphones'
  | 'rocket';

export const AVATAR_ICONS: { id: AvatarIconId; label: string }[] = [
  { id: 'letter', label: 'Inicial do nome' },
  { id: 'astronaut', label: 'Astronauta' },
  { id: 'star', label: 'Estrela' },
  { id: 'bolt', label: 'Raio' },
  { id: 'gamepad', label: 'Controle' },
  { id: 'crown', label: 'Coroa' },
  { id: 'ghost', label: 'Fantasma' },
  { id: 'cat', label: 'Gato' },
  { id: 'flame', label: 'Chama' },
  { id: 'planet', label: 'Planeta' },
  { id: 'headphones', label: 'Headset' },
  { id: 'rocket', label: 'Foguete' },
];

const VALID_IDS = new Set<string>(AVATAR_ICONS.map((i) => i.id));

export function parseAvatarToken(raw: string | undefined | null): { hex: string; icon: AvatarIconId } {
  if (!raw) return { hex: '#FF5500', icon: 'letter' };
  const idx = raw.indexOf(':');
  if (idx === -1) return { hex: raw, icon: 'letter' };
  const hex = raw.slice(0, idx) || '#FF5500';
  const candidate = raw.slice(idx + 1);
  return { hex, icon: VALID_IDS.has(candidate) ? (candidate as AvatarIconId) : 'letter' };
}

export function formatAvatarToken(hex: string, icon: AvatarIconId): string {
  const cleanHex = hex.split(':')[0] || '#FF5500';
  return icon === 'letter' ? cleanHex : `${cleanHex}:${icon}`;
}

export function AvatarGlyph({ icon, sizePx }: { icon: AvatarIconId; sizePx: number }): ReactNode {
  const uid = useId();
  const s = Math.max(13, Math.round(sizePx * 0.6));
  const common = {
    width: s,
    height: s,
    viewBox: '0 0 24 24',
    fill: 'none',
    stroke: 'currentColor',
    strokeWidth: 2,
    strokeLinecap: 'round' as const,
    strokeLinejoin: 'round' as const,
  };

  switch (icon) {
    case 'astronaut':
      return (
        <svg {...common}>
          <path d="M6 11a6 6 0 1 1 12 0v3a4 4 0 0 1-4 4h-4a4 4 0 0 1-4-4v-3z" />
          <rect x="8.5" y="9.5" width="7" height="4.5" rx="2" fill="currentColor" stroke="none" />
          <path d="M4 12h1.5M18.5 12H20M9 18v2.5M15 18v2.5" />
        </svg>
      );
    case 'star':
      return (
        <svg {...common}>
          <path d="M12 3.2l2.6 5.4 5.9.8-4.3 4.2 1 5.9L12 16.7l-5.2 2.8 1-5.9-4.3-4.2 5.9-.8L12 3.2z" fill="currentColor" stroke="none" />
        </svg>
      );
    case 'bolt':
      return (
        <svg {...common}>
          <path d="M13 2.5L5.5 13.5h5.8L10.5 21.5l8-11h-5.8L13 2.5z" fill="currentColor" stroke="none" />
        </svg>
      );
    case 'gamepad':
      return (
        <svg {...common}>
          <rect x="3" y="7" width="18" height="11" rx="4.5" />
          <path d="M8 11v3M6.5 12.5h3" />
          <circle cx="15" cy="11.5" r="1.1" fill="currentColor" stroke="none" />
          <circle cx="17.2" cy="13.5" r="1.1" fill="currentColor" stroke="none" />
        </svg>
      );
    case 'crown':
      return (
        <svg {...common}>
          <path d="M3.5 17.5l1.5-9 4.5 4 2.5-5.5 2.5 5.5 4.5-4 1.5 9h-17z" fill="currentColor" stroke="none" />
        </svg>
      );
    case 'ghost':
      return (
        <svg {...common}>
          <mask id={`m-${uid}`}>
            <path d="M5.5 19.8V10.8a6.5 6.5 0 1 1 13 0v9l-2.15-2-2.15 2-2.2-2-2.15 2-2.15-2-2.2 2z" fill="white" />
            <circle cx="9.6" cy="10.6" r="1.35" fill="black" />
            <circle cx="14.4" cy="10.6" r="1.35" fill="black" />
          </mask>
          <rect width="24" height="24" fill="currentColor" stroke="none" mask={`url(#m-${uid})`} />
        </svg>
      );
    case 'cat':
      // Silhueta simétrica de gatinho com orelhas pontudas, olhinhos expressivos e focinho recortados via máscara!
      return (
        <svg {...common}>
          <mask id={`m-${uid}`}>
            <path
              d="M4.2 3.8 L9.4 7.6 Q12 7.0 14.6 7.6 L19.8 3.8 L20.4 12.4 C20.7 17.2 17.0 20.4 12 20.4 C7.0 20.4 3.3 17.2 3.6 12.4 Z"
              fill="white"
              stroke="white"
              strokeWidth="1.1"
              strokeLinejoin="round"
            />
            <ellipse cx="8.7" cy="12.6" rx="1.4" ry="1.6" fill="black" />
            <ellipse cx="15.3" cy="12.6" rx="1.4" ry="1.6" fill="black" />
            <path d="M10.7 15.3 H13.3 L12 16.9 Z" fill="black" />
          </mask>
          <rect width="24" height="24" fill="currentColor" stroke="none" mask={`url(#m-${uid})`} />
        </svg>
      );
    case 'flame':
      return (
        <svg {...common}>
          <path d="M12.5 3c.5 3.5-2.5 5-2.5 8a2.5 2.5 0 0 0 5 0c0-1.5-.5-2.5-.5-2.5 2.5 1.5 4 4.2 4 6.8a6.5 6.5 0 1 1-13 0c0-4.2 3.5-7.8 7-12.3z" fill="currentColor" stroke="none" />
        </svg>
      );
    case 'planet':
      // Saturno com esfera sólida e anel inclinado passando por trás do topo e pela frente da base!
      return (
        <svg {...common}>
          <mask id={`m-${uid}`}>
            <g transform="rotate(-24 12 12)">
              <circle cx="12" cy="12" r="5.5" fill="white" />
              <path d="M1.5 12 A10.5 3.3 0 0 0 22.5 12" fill="none" stroke="black" strokeWidth="3.7" />
              <ellipse cx="12" cy="12" rx="10.3" ry="3.2" fill="none" stroke="white" strokeWidth="1.9" />
              <path d="M6.5 12 A5.5 5.5 0 0 1 17.5 12 Z" fill="white" />
            </g>
          </mask>
          <rect width="24" height="24" fill="currentColor" stroke="none" mask={`url(#m-${uid})`} />
        </svg>
      );
    case 'headphones':
      return (
        <svg {...common}>
          <path d="M4.5 14v-2a7.5 7.5 0 0 1 15 0v2" />
          <rect x="3.5" y="13" width="3.5" height="6" rx="1.5" fill="currentColor" />
          <rect x="17" y="13" width="3.5" height="6" rx="1.5" fill="currentColor" />
        </svg>
      );
    case 'rocket':
      // Foguete espacial simétrico inclinado a 45° com escotilha circular, aletas laterais e propulsor!
      return (
        <svg {...common}>
          <mask id={`m-${uid}`}>
            <g transform="rotate(45 12 12)">
              <path d="M12 2.2 C15.5 5.6 16.4 10.2 16.0 15.2 H8.0 C7.6 10.2 8.5 5.6 12 2.2 Z" fill="white" />
              <path d="M8.0 11.6 L4.3 15.2 L5.3 17.4 L8.4 15.2 Z M16.0 11.6 L19.7 15.2 L18.7 17.4 L15.6 15.2 Z" fill="white" stroke="white" strokeWidth="0.5" strokeLinejoin="round" />
              <path d="M10.0 16.6 H14.0 L12 21.5 Z" fill="white" />
              <circle cx="12" cy="9.6" r="2.1" fill="black" />
            </g>
          </mask>
          <rect width="24" height="24" fill="currentColor" stroke="none" mask={`url(#m-${uid})`} />
        </svg>
      );
    default:
      return null;
  }
}
