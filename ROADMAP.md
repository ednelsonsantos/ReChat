# Roadmap do RedstoneChat

## Onde estamos (2026-12-15)

O app oficial é o **RedstoneChat** (`apps/redstone-chat`): tela XAML em Rust
com o Prose como motor, testado no Lumia com xmpp.social.br e isacloud.im. O
que cada item fez e o resultado dos testes estão no [CHANGELOG.md](CHANGELOG.md).

Pronto (as tabelas abaixo ficam como registro do plano):

- **2A:** contatos, presença, convites, histórico local e do servidor (MAM),
  carbons, SRV, CSI, caps, várias contas (até 2, com 1 GB de memória ou mais) e
  retomada de sessão (XEP-0198) na conexão principal e na vigia. O login (SASL e
  bind) passou do tokio-xmpp para o `connector.rs`; quando a retomada é recusada,
  o app confere no arquivo do servidor (MAM) o que ficou sem confirmação e reenvia
  o que faltou. Essas mensagens sem confirmação ficam guardadas em arquivo
  (`pendentes.txt`) e sobrevivem ao app fechado pelo Windows. Fila de envio sem
  conexão (`outqueue.rs`, `fila-envio.txt`): texto, voz e anexo mandados sem rede
  aparecem com um relógio e saem sozinhos quando a conexão volta, como no Conversations;
  correção e reação também esperam na fila.
- **2B:** ✓✓ de leitura, "digitando", editar, retirar, responder, reações,
  formatação (*negrito*, _itálico_, `código`), bloquear contato, busca e silenciar.
- **2C:** salas, salas salvas, senha de sala, avisos por sala e OMEMO nas salas fechadas.
- **2D:** fotos, câmera, arquivos, voz, avatares, nome do perfil, mensagem de
  status, figurinhas, GIFs e prévia de links.
- **2E:** OMEMO.
- **2F:** notificações, vigia em segundo plano, bloco com não lidas e configurações.
- **2G:** mensagens de desconhecidos seguradas na guia CONVITES (ideia do antispam),
  silenciar e avisos por sala (ideia do triggers).
- **2H:** balões, horário, nomes, bolinha de presença, botão voltar, ícones e
  tela de abertura.

**Próximo: testes finais atrás de bugs.** Falta validar no aparelho a conferência
no arquivo do servidor depois de uma retomada recusada (mais de 1 h fora). Depois,
se fizer falta:

- fila sem conexão também para figurinha e GIF;
- salas: criar sala, moderação (expulsar e banir) e apelido por sala (este precisa de patch no Prose);
- do Gajim: respostas rápidas, localização, ícone do app do contato e aniversários;
- tela dividida (lista e conversa) no Continuum, como na maquete de `Layout/`;
- login: SCRAM-PLUS e SASL2/Bind2. Não dependem mais do tokio-xmpp, porque o login
  agora é do app (`connector.rs`); o isaCloud já oferece o SASL2.

## Fase 1 (concluída, 2026-11-16)

O núcleo foi validado de ponta a ponta no Lumia 640 XL (Windows 10 Mobile 1703):

- TLS 1.3 com `rustls` + `rustls-rustcrypto` (handshake de 29 ms no aparelho);
- login SCRAM-SHA-1 e SCRAM-SHA-256, PLAIN; bind, ping, presença;
- sessão contínua com reconexão automática; tela XAML em Rust (sem projeção);
- conversa em tempo real entre domínios diferentes (`xmpp.social.br` <-> `isacloud.im`)
  e com o servidor de testes; senha no cofre do Windows;
- pedidos de presença aprovados manualmente (`/aceitar`): validado com o Gajim,
  que passou a ver o Lumia "Disponível".

## Fase 2: melhorias e funções de cliente completo

Referência: o que o [Gajim](https://gajim.org/) oferece (reações, respostas,
mensagens de voz, grupos, criptografia de ponta a ponta, envio de arquivos,
sincronização entre aparelhos), traduzido nas extensões XMPP (XEPs) que fazem
cada coisa. O Gajim é classificado no xmpp.org como cliente com compatibilidade
"Core" em mensagens instantâneas. A lista abaixo foi ordenada pelo que mais
melhora o uso diário no Lumia, considerando os limites do aparelho (1 GB de RAM,
ARM32, só dependências que compilem para `thumbv7a-uwp-windows-msvc`).

Legenda de esforço: P = pequeno (dias), M = médio, G = grande (semanas).

### 2A. Base de um cliente de verdade (prioridade alta)

| Função | Padrão | O que resolve | Esforço |
| --- | --- | --- | --- |
| Lista de contatos (roster) | RFC 6121 | Ver e escolher contatos, em vez do campo "Para" digitado | M |
| Aprovar/recusar presença com botões | RFC 6121 | Substitui o `/aceitar`; recusar também (`unsubscribed`) | P |
| Várias conversas | — | Uma tela de conversa por contato, com aviso de mensagem nova | M |
| Histórico local | — | A conversa não some ao fechar o app (arquivo na pasta do app) | M |
| Histórico do servidor | XEP-0313 (MAM) | Buscar o que chegou com o app fechado ou em outro aparelho | M |
| Cópias entre aparelhos | XEP-0280 (Carbons) | O que você manda pelo Gajim aparece no Lumia e vice-versa | P |
| Retomar a sessão ✓ | XEP-0198 (Stream Management) | Não perder mensagens quando a rede cai; reconexão rápida | M |
| Achar o servidor pelo DNS | RFC 6120 + SRV | Contas cujo servidor não é o próprio domínio (ex.: isacloud.im -> im.isacloud.cc) | P |
| Login com channel binding | SCRAM-*-PLUS, XEP-0440 | Proteção contra intermediário no TLS; alguns servidores preferem | P |
| Login moderno | XEP-0388 (SASL2) + XEP-0386 (Bind2) | Menos idas e voltas no login (bom para rede móvel); o isacloud já oferece | M |
| Economia de bateria | XEP-0352 (CSI) | Avisar o servidor quando o app está em segundo plano | P |
| Recursos anunciados | XEP-0030 (Disco) + XEP-0115 (Caps) | Outros clientes sabem o que o Lumia suporta | P |

### 2B. Conversa mais rica

| Função | Padrão | O que resolve | Esforço |
| --- | --- | --- | --- |
| Confirmação de entrega | XEP-0184 (Receipts) | Saber se a mensagem chegou ao aparelho do contato | P |
| Lido / visto | XEP-0333 (Chat Markers) | "Visto" como nos outros apps | P |
| "Digitando..." | XEP-0085 (Chat States) | Mostrar e enviar o aviso de digitação | P |
| Corrigir a última mensagem | XEP-0308 | Editar mensagem enviada | P |
| Apagar mensagem | XEP-0424 | Retirar mensagem enviada | P |
| Respostas | XEP-0461 | Responder citando uma mensagem | P |
| Reações | XEP-0444 | Reagir com emoji | P |
| Formatação | XEP-0393 (Message Styling) | *negrito*, _itálico_, `código` (a boas-vindas do isacloud usa) | P |
| Bloquear contato | XEP-0191 | Bloquear spam | P |

### 2C. Grupos

| Função | Padrão | O que resolve | Esforço |
| --- | --- | --- | --- |
| Salas de grupo | XEP-0045 (MUC) | Entrar e conversar em grupos/canais (ex.: Guia XMPP do isacloud) | G |
| Salas salvas | XEP-0402 (Bookmarks 2) | Lembrar as salas, sincronizado com o Gajim | M |

### 2D. Mídia e perfil

| Função | Padrão | O que resolve | Esforço |
| --- | --- | --- | --- |
| Enviar arquivos e fotos | XEP-0363 (HTTP Upload) | Fotos da câmera do Lumia; precisa de cliente HTTPS (já temos TLS) | M |
| Ver imagens recebidas | XEP-0066 (OOB) | Mostrar links de arquivo como imagem | M |
| Avatares | XEP-0084 / XEP-0153 | Foto dos contatos e a sua | M |
| Apelido e perfil | XEP-0172 / XEP-0292 (vCard4) | Nome em vez do endereço | P |
| Mensagens de voz | XEP-0363 + gravação | Gravar pelo microfone do Lumia | G |

### 2E. Privacidade

| Função | Padrão | O que resolve | Esforço |
| --- | --- | --- | --- |
| Criptografia de ponta a ponta | XEP-0384 (OMEMO) | Mensagens que nem o servidor lê; padrão do Gajim/Conversations | G |

OMEMO é a parte mais pesada: precisa do protocolo Signal (X3DH, Double Ratchet)
em Rust que compile para ARM32, mais armazenamento seguro das chaves. Antes de
começar, um experimento como o `experiments/tls-check` para escolher a biblioteca.

### 2F. Plataforma do Lumia

| Função | Como | O que resolve | Esforço |
| --- | --- | --- | --- |
| Notificações | Toast do Windows (WinRT) | Aviso de mensagem nova com o app em segundo plano | M |
| Continuar conectado em segundo plano | Tarefa de fundo / atividade de socket do UWP | Receber com a tela apagada; o Windows 10 Mobile limita muito | G |
| Tela de configurações | XAML | Conta, servidor, notificações, sair | P |

### 2G. Ideias vindas dos plugins do Gajim

Da [lista de plugins do Gajim](https://gitlab.com/gajim/gajim-plugins/-/wikis/pages),
os que fazem sentido num celular e ainda não estão acima:

| Plugin do Gajim | Ideia para o Lumia | Padrão | Esforço |
| --- | --- | --- | --- |
| antispamplugin | Segurar mensagens de quem não está nos contatos (spam em servidores públicos) | — | P |
| quickrepliesplugin | Respostas rápidas prontas, úteis com o teclado pequeno | — | P |
| setlocationplugin | Compartilhar localização com o GPS do Lumia | XEP-0080 | M |
| urlimagepreviewplugin / imageplugin | Prévia de imagens e links na conversa | XEP-0066 | M |
| clientsiconsplugin | Mostrar de qual app o contato está falando (Gajim, Conversations...) | XEP-0115 | P |
| emoticonpackplugin | Emojis e pacotes de emoticons | — | P |
| triggersplugin | Regras de notificação (silenciar contato, só avisar de alguns) | — | M |
| birthdayreminderplugin | Lembrar aniversários do perfil dos contatos | XEP-0292 | P |
| syntaxhighlightplugin / latexplugin | Código e fórmulas formatados | — | M |
| OpenPGPplugin / pgpplugin | Criptografia OpenPGP, alternativa ao OMEMO (menos usada hoje) | XEP-0373/0374 | G |

Já cobertos acima: omemogajimplugin (2E), httpuploadplugin e filesharingplugin
(2D), chatstateplugin (2B), offlinebookmarksplugin (2C). Deixados de fora por
serem do desktop Linux ou obsoletos: integração com Ubuntu/GNOME/Wicd/Snarl/MPRIS,
Juick, Hamster, whiteboard, OTR, tictactoe, temas e teclado.

### 2H. Interface (próxima etapa)

| Função | Como | O que resolve | Esforço |
| --- | --- | --- | --- |
| Balões de mensagem | Lista XAML com modelo de item (enviadas à direita, recebidas à esquerda) | Conversa legível, como nos outros apps | M |
| Horário das mensagens | O Prose já guarda a data de cada mensagem | Saber quando foi dito | P |
| Nomes em vez de endereços | Apelido do roster / perfil (o Prose já carrega) | "Ana" em vez de `ana@exemplo.org` | P |
| Avatares | O Prose já baixa (XEP-0084); mostrar na lista e na conversa | Reconhecer o contato de relance | M |
| Botão voltar do aparelho | `SystemNavigationManager.BackRequested` | Voltar da conversa para a lista pelo botão do Lumia | P |
| Indicador de estado | Bolinha colorida (online, ausente, offline) | Estado sem ler texto | P |
| Ícones e tela de abertura próprios | Assets do pacote | Identidade do RedstoneChat | P |

### Para o futuro: chaves GIPHY e KLIPY fora do pacote

As chaves que saíram no primeiro appx público foram revogadas em 2026-11-29.

O pacote público já sai sem chaves e sem busca de GIF
(`scripts\package-uwp.ps1 -Publico`). Para ele ter GIF de novo:

1. **Chave de cada pessoa, em Configurações.** Guardada no cofre do Windows; sem
   chave, o botão GIF explica como conseguir uma. O pacote público sai sem chave. (esforço P)
2. **Servidor intermediário**, só se o app for distribuído para muita gente: a chave
   fica no servidor e o app não a conhece. Precisa de hospedagem, limite de uso,
   conferir os termos dos serviços e proteger as buscas, que passariam por ele. (esforço M)

### Fora do plano por enquanto

- **Chamadas de áudio e vídeo** (Jingle, XEP-0166/0167): exigem pilha de mídia
  pesada para o 640 XL. Rever depois da fase 2.
- **Push** (XEP-0357): no Windows 10 Mobile dependeria do serviço de push da
  Microsoft (WNS) e de um componente no servidor.

## Ordem sugerida

1. 2H: interface (balões, horário, nomes, avatares, botão voltar).
2. 2A: carbons e Stream Management (o app passa a não perder nada); CSI.
3. 2B inteira (funções pequenas que dão a cara de app moderno).
4. 2D: envio de fotos.
5. 2C: grupos (o Prose já tem MUC).
6. 2F: notificações e tela de configurações.
7. 2E: OMEMO (o Prose já monta o libsignal no Lumia; falta testar cifrar e decifrar).

## Prose como motor

O `prose-core-client` roda no Lumia desde 2026-11-16 (`experiments/prose-arm`):
o `windows-sys` e o `tokio-xmpp` são corrigidos no build (`scripts/prose`), o
SQLite vai embutido, e o tokio funciona no sandbox do UWP. Ele já implementa
boa parte da fase 2 (roster, MAM, MUC, avatares, OMEMO), então cada função nova
começa por ligar a tela ao que o Prose oferece. Limitações em
`experiments/prose-arm/README.md` (rustls-rustcrypto alpha; patches a refazer
se o Prose atualizar o `windows-sys` ou o `tokio-xmpp`).
