# S1: socket broker (SocketActivityTrigger) no Lumia

Pergunta: o Windows 10 Mobile 1703 guarda o socket do app e o acorda quando
chega dado, para receber mensagens com o app pausado ou fechado, sem servidor
de push?

## Como rodar

1. No PC: `python experiments/socket-broker/server.py --every 60` (manda uma
   linha a cada 60 s; registra o que o Lumia responde). A rede do PC precisa
   estar como **Privada** no Windows (em "Pública" o firewall bloqueia o
   Lumia). Alternativa sem mexer no PC: `portainer-stack.yml` num servidor Linux com Docker (no Portainer, por exemplo).
2. `.\scripts\package-uwp.ps1 -App broker-check` e instalar no Lumia.
3. No app, **Conectar**: pede acesso a tarefas de fundo, registra a tarefa
   (SocketActivityTrigger, dentro do app, sem EntryPoint), conecta um
   `StreamSocket`, manda "OLA" e entrega o socket ao Windows.
4. Sair do app e apagar a tela. Cada linha do PC deve acordar o app, que
   mostra notificação, atualiza o bloco, responde "recebi: ..." e devolve o
   socket ao Windows.

## Resultado (2026-11-16/17, Lumia 640 XL, Windows 10 Mobile 1703)

| Etapa | Resultado |
| --- | --- |
| `RequestAccessAsync` | 5 (permitido conforme a economia de bateria) |
| Registro da tarefa (`SocketActivityTrigger`, processo único) | ok |
| `StreamSocket` conecta no PC, `EnableTransferOwnership`, `TransferOwnership` | ok |
| Linha do PC com o app fora da tela | **acordou o app**: notificação "Mensagem 1 do PC" e resposta "recebi" ao PC 1 s depois |
| 5 linhas seguidas (1 por minuto), app aberto, pausado e **fechado pelo seletor de tarefas** | **5 de 5**: notificação no Lumia e "recebi" no PC entre 0 e 7 s depois |

**O socket broker funciona no Lumia 640 XL**, inclusive com o app fechado: o
Windows guarda o socket, inicia o app em segundo plano quando chega dado
(OnBackgroundActivated, processo único) e o app lê, notifica, responde e
devolve o socket. Atraso de até 7 s quando o app precisa ser iniciado do zero.

Log do servidor (2026-11-17):

```
[18:34:21] conectou: ('10.0.0.23', 55371)
[18:34:21] do Lumia: OLA do Lumia
[18:35:21] enviado: Mensagem 1 do PC (18:35:21)
[18:35:23] do Lumia: recebi: Mensagem 1 do PC (18:35:21)
[18:36:22] enviado: Mensagem 2 do PC (18:36:22)
[18:36:29] do Lumia: recebi: Mensagem 2 do PC (18:36:22)
[18:37:22] enviado: Mensagem 3 do PC (18:37:22)
[18:37:22] do Lumia: recebi: Mensagem 3 do PC (18:37:22)
[18:38:22] enviado: Mensagem 4 do PC (18:38:22)
[18:38:24] do Lumia: recebi: Mensagem 4 do PC (18:38:22)
[18:39:23] enviado: Mensagem 5 do PC (18:39:23)
[18:39:30] do Lumia: recebi: Mensagem 5 do PC (18:39:23)
```

## S2: TLS com o broker (2026-11-17)

Servidor com TLS na porta 5298 (`server.py`, certificado de teste ECDSA P-256
em `certs/`; chaves fora do git). Duas conexões do Lumia, cada uma entregue
ao broker com um id próprio:
- **TLS rustls**: TLS 1.3 (`TLS13_AES_256_GCM_SHA384`) feito no app sobre o
  `StreamSocket`; as chaves ficam na memória do processo;
- **TLS Windows**: `UpgradeToSslAsync` (TLS 1.2, ECDHE-ECDSA-AES256-GCM); o
  sistema guarda as chaves junto com o socket.

| Momento | TLS rustls | TLS Windows |
| --- | --- | --- |
| App pausado (Mensagem 1) | recebeu e respondeu (19:16:53) | recebeu e respondeu (19:17:11) |
| **App fechado** (Mensagem 2) | **chaves perdidas**: processo novo, conexão fechada | **recebeu e respondeu** (19:18:11) |
| App fechado (Mensagem 3) | — | **recebeu e respondeu** (19:19:11) |

**Conclusão: o TLS do Windows é o caminho.** Com ele o broker entrega dados
cifrados mesmo quando o Windows inicia o app do zero. O rustls só serviria
com o app pausado; fechado, exigiria reconectar a cada mensagem.

Problemas no caminho (corrigidos):
- relógio do Lumia ~40 min atrasado: certificado "ainda não válido" (rustls)
  e `0x800B0101` (Windows). Certificados de teste agora valem desde 2 dias antes;
- depois de atualizar o app, a tarefa antiga continua em `AllTasks` mas não
  vale (`TransferOwnership` 0x80070490). Recomeçar a cada abertura:
  `Unregister`, `RemoveAccess`, `RequestAccessAsync`, `Register`;
- ativação `SocketClosed` vem sem socket (0x800710D8 / 0x8000000E);
- o TLS 1.3 manda dados depois do handshake (ticket de sessão): o rustls
  acordou o app sem texto e gerou uma notificação vazia; ignorar leituras vazias;
- **acordar sem dados**: depois da Mensagem 3, o Windows acordou o app de novo
  na conexão tls-windows sem nada para ler (a mensagem já tinha sido lida; ela
  pode chegar em mais de um pacote). O app esperou 10 s (`LoadAsync`
  0x800005B4), desistiu sem devolver o socket e a conexão caiu. Agora: espera
  curta (2 s) e, sem texto, devolve o socket ao Windows sem notificar;
- **keepalive com mensagem dentro**: depois de 2 ou 3 mensagens, o Windows
  passou a acordar o app a cada minuto só com `KeepAliveTimerExpired` (e
  iniciando o processo do zero a cada vez), mesmo com mensagens chegando. O
  app devolvia o socket sem ler, e as mensagens 4 a 9 ficaram paradas nele até
  a conexão cair. Agora todo despertar com socket tenta ler (0,5 s no keepalive).

### Resultado final do S2 (2026-11-17, 20:58-21:04)

Com a leitura em todo despertar (inclusive keepalive), TLS do Windows, app
fechado:

| Mensagem | Resposta do Lumia |
| --- | --- |
| 1 (20:59:10) | imediata |
| 2 (21:00:10) | 2 s |
| 3 (21:01:10) | 66 s: o Windows não acordou na chegada; lida no despertar seguinte, junto com a 4 |
| 4 (21:02:11) | 5 s |
| 5 (21:03:12) | 1 s |

**5 de 5, conexão viva.** Às vezes o despertar da chegada não vem, mas o
seguinte (keepalive ou próxima mensagem) lê o que ficou; pior caso visto: ~1 min.
Proteção extra: qualquer erro de leitura que não seja o fim da conexão também
devolve o socket ao Windows (antes, desistir derrubava a conexão).

## S3a: vigia XMPP num servidor real (2026-11-17)

`crates/lumia-app/src/watcher.rs`: login XMPP completo sobre o `StreamSocket`
com o TLS do Windows (sem tokio e sem rustls): TCP, STARTTLS,
`UpgradeToSslAsync` **com a validação de certificado do Windows**, SCRAM,
bind (`RedstoneChat-vigia`), presença, carbons e CSI. Botão "Vigia XMPP" no
broker-check; a conexão vai para o broker.

Resultado no Lumia, conta `voce@exemplo.org`, app fechado,
mensagens mandadas pelo Gajim (`voce2@exemplo.org`):

```
[20:12:32] ACORDOU: SocketActivity (socket xmpp-vigia)
[20:12:32] vigia recebeu 891 bytes: <message type='chat' to='voce@exemplo.org' ...
[20:12:32] vigia: mensagem de voce2@exemplo.org
[20:12:38] broker-check iniciado (processo novo)
[20:12:39] ACORDOU: SocketActivity (socket xmpp-vigia)
[20:12:39] vigia: mensagem de voce2@exemplo.org
[20:12:44] ...mensagem de voce2@exemplo.org
[20:12:46] ...mensagem de voce2@exemplo.org
```

- o Windows do Lumia **confiou no certificado do xmpp.social.br** (o risco das
  raízes antigas não aconteceu neste servidor) e o TLS 1.2 bastou;
- com o app fechado, **cada mensagem iniciou o app em segundo plano** e virou
  notificação em cerca de 1 s; na central de ações apareceram remetente e
  texto ("teste", "testando ok", "ah"), às 21:12;
- "teste" apareceu duas vezes: possível duplicata (a ser evitada no S3b pelo
  id da mensagem).

## S3b: vigia robusta (2026-11-17)

`watcher::Inbox` (6 testes no PC): stanzas partidas entre despertares
(sobra e ids vistos num arquivo), filtros (repetidas pelo id, "digitando",
recibos, carbons enviados), carbons recebidos desembrulhados, aviso próprio
para OMEMO, respostas a ping e `service-unavailable` para outras consultas.
No broker-check: conta da vigia no cofre depois do login aceito e reconexão
sozinha em segundo plano quando a conexão cai.

Resultado no Lumia (xmpp.social.br, app fechado, mensagens do Gajim):

| Teste | Resultado |
| --- | --- |
| Login | TCP 160 ms, TLS do Windows 220 ms (certificado validado), SCRAM-SHA-256, bind, CSI, carbons |
| Primeiro despertar (3568 bytes: presenças, resposta dos carbons) | 0 mensagens: nada notificado à toa |
| Mensagens normais | notificadas com remetente e texto |
| Mensagem OMEMO | "Nova mensagem criptografada (OMEMO). Abra o RedstoneChat para ler." |
| Bateria (Configurações > Bateria) | Broker Check 6% em uso, **0% em segundo plano** |

Repetidas: o mesmo texto mandado duas vezes são duas mensagens (ids
diferentes) e gera duas notificações, como deve; o filtro descarta a mesma
mensagem chegando duas vezes (ex.: direta e como carbon).

### Teste longo (2026-11-17, ~1 h com o celular parado)

| Hora (relógio do celular) | Evento |
| --- | --- |
| 21:53-22:03 | mensagens normais e OMEMO notificadas |
| 22:29 | mensagem notificada (40+ min depois de ligar a vigia) |
| 22:47 | a conexão tinha caído; a vigia entrou de novo sozinha |
| 22:49 | keepalive achou o socket fechado (`DataWriter.StoreAsync` 0x80000013); a reconexão não conectou em 20 s (`ConnectAsync` 0x800005B4); toast "Desconectada" e a vigia parou |
| bateria | Broker Check: 4% em segundo plano na hora; celular de 68% para 65% |

Conclusão: a vigia entrega e se reconecta, mas quando a reconexão falha
(rede ainda dormindo com a tela apagada) **ninguém a acorda de novo**: sem
socket, o broker não tem o que vigiar. Correção: tarefas de fundo extras
para tentar de novo, `SystemTrigger` InternetAvailable (a rede voltou),
`TimeTrigger` de 15 min (rede de segurança) e ServicingComplete (app
atualizado: registrar de novo).

### Teste da noite no RedstoneChat (2026-11-17/18)

Bateria: RedstoneChat **22% em segundo plano**. O log mostrou a causa: a cada
~65 s, `KeepAliveTimerExpired` → leitura de 0,5 s sem dado → o prazo
cancelava a leitura com `IAsyncInfo.Cancel`, e **cancelar a leitura fecha o
socket**; o espaço do keepalive falhava (`StoreAsync` 0x80000013,
RO_E_CLOSED) e a vigia entrava de novo (TCP + TLS + SCRAM + bind) **a cada
minuto, a noite toda** (centenas de logins). Nenhuma mensagem foi notificada
com o celular parado: apareceram só ao abrir o app (pelo histórico).
Redes dormindo de madrugada: `ConnectAsync` 0x800005B4 / 0x80072AF9; o
gatilho de 15 min reconectou depois.

Correções:
- leitura sem dado no prazo desiste com `IStreamSocket3.CancelIOAsync`
  (cancela sem fechar o socket), como no exemplo da Microsoft;
- socket entregue com `TransferOwnershipWithContextAndKeepAliveTime`, keepalive
  de **15 min** (antes: o padrão, ~1 min).

## Próximo: S3 (RedstoneChat)

Conector do Prose (`ServerConnector` do tokio-xmpp) sobre o `StreamSocket`:
conexão TCP, negociação XMPP até o STARTTLS, `UpgradeToSslAsync` e o resto
do stream pelo TLS do Windows; socket entregue ao broker quando o app sai
da tela. Riscos a medir:
- o Windows 10 Mobile 1703 só vai até o TLS 1.2 (os servidores públicos aceitam);
- a lista de CAs do celular pode não ter raízes novas (ex.: Let's Encrypt):
  nesse caso, aceitar "Untrusted" no Windows e validar a cadeia no app com o
  `webpki-roots` (o socket informa o certificado do servidor e os intermediários);
- sem Stream Management no tokio-xmpp: keepalive pelo broker e, se a conexão
  cair, reconectar e buscar o que chegou no arquivo do servidor (MAM). Depois
  resolvido no app: a retomada de sessão (XEP-0198) foi feita na vigia e na
  conexão principal, com o login próprio (ver CHANGELOG, dezembro de 2026).

Problema no caminho: a rede Ethernet do PC estava como "Pública", e o
firewall do Windows recusava a conexão do Lumia (`ConnectAsync` estourava o
prazo, 0x800705B4). Trocar para "Privada" resolveu.
