// Novidades de cada versão, escritas para quem usa o app (o histórico técnico fica em docs/CHANGELOG.md).
// Versão mais nova primeiro. Ao lançar uma versão, acrescente a entrada dela aqui.

export interface ReleaseNote {
  version: string;
  date: string;
  items: string[];
}

export const RELEASE_NOTES: ReleaseNote[] = [
  {
    version: '1.0.1',
    date: '28/11/2026',
    items: [
      'Salas com senha: ao criar a sala ou transmitir, defina uma senha. Quem entrar precisa digitá-la, e quem errar 5 vezes espera 10 minutos.',
      'Placas de vídeo mais antigas: o ArcaCast testa o encoder antes de entrar ao vivo e, se ele não aguentar, troca sozinho para um modo compatível. O modo que funcionou fica salvo para as próximas vezes.',
      'A transmissão volta sozinha se o vídeo falhar no meio (por exemplo, quando o driver da placa reinicia).',
      'Quem assiste não vê mais a tela ficar preta por causa de um erro de decodificação.',
      'Ajustes ganhou "Copiar diagnóstico" e "Abrir pasta de logs" para ajudar quando algo não funcionar.',
      'Novidades e a versão do app agora aparecem no canto inferior esquerdo da tela inicial.',
    ],
  },
  {
    version: '1.0.0',
    date: '28/11/2026',
    items: [
      'Primeira versão publicada no GitHub, com atualização automática (nunca no meio de uma sala).',
      'Transmita a tela, uma janela ou a webcam, com até 2 transmissões ao mesmo tempo na sala.',
      'Cada tela pode ir para uma janela separada e ser levada a outro monitor.',
      'Pedidos de amizade: adicione pelo código e a outra pessoa aceita.',
      'Áudio por aplicativo, mesmo dos apps que ainda não estão tocando nada.',
    ],
  },
];
