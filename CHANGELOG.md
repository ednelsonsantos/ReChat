# Changelog

Mudanças do projeto Xmpp-Rust: o cliente XMPP em Rust para o Windows 10 Mobile e o RedstoneChat, o app que saiu dele.

Cada data reúne o que entrou no código, o que foi testado no aparelho e o que a análise dos logs mostrou. Os commits entre parênteses são do repositório onde o app é desenvolvido (privado); este repositório começa com uma cópia do estado de 2026-11-22.

**Aparelho de teste:** Lumia 640 XL com Windows 10 Mobile 1703 (build 15063), instalação pelo Portal de Dispositivos.

**Servidores de teste:**
- Prosody 13 próprio, num servidor Linux de casa, nas primeiras fases.
- Servidores públicos reais depois: xmpp.social.br e isacloud.im, servidos por im.isacloud.cc.

**Clientes do outro lado:** Gajim, Conversations, Monal e isaCloud.

**Legenda:**
- ✅ validado no Lumia
- 🧪 no pacote, esperando teste no aparelho
- ⚠️ problema conhecido


## Testes no aparelho em fotos

Prints tirados no Lumia durante os testes, em ordem. Contas, contatos e o endereço da rede de casa foram trocados por dados fictícios (as tarjas amarelas: `voce@exemplo.org`, Ana, Bia, `10.0.0.x`); avatares e rostos ficam cobertos. Os 58 prints estão em `prints-teste/publicas/`, e a página `prints-teste/galeria.html` mostra todos com legenda.

| | | |
|---|---|---|
| <img src="prints-teste/publicas/04-primeira-tela-xaml.png" alt="Primeira tela em Rust + XAML no Lumia" width="240"> | <img src="prints-teste/publicas/01-login-recusado.png" alt="Login recusado tratado" width="240"> | <img src="prints-teste/publicas/07-tokio-no-lumia.png" alt="tokio rodando no Lumia: 6 de 6 testes" width="240"> |
| 2026-11-15: primeira tela em Rust + XAML | 2026-11-15: login recusado, com o erro explicado | 2026-11-16: o tokio no Lumia, 6 de 6 testes |
| <img src="prints-teste/publicas/08-redstonechat-primeira-tela.png" alt="Primeira tela do RedstoneChat" width="240"> | <img src="prints-teste/publicas/09-notificacoes-segundo-plano.png" alt="Notificações vindas do segundo plano" width="240"> | <img src="prints-teste/publicas/13-segundo-plano-redstonechat.png" alt="RedstoneChat permitido em segundo plano" width="240"> |
| 2026-11-16: nasce o RedstoneChat | 2026-11-17: avisos chegando com o app fechado (Broker Check) | 2026-11-18: RedstoneChat sempre permitido em segundo plano |
| <img src="prints-teste/publicas/p22-entrar-no-redstonechat.png" alt="Tela de entrada do RedstoneChat" width="240"> | <img src="prints-teste/publicas/p23-conversas.png" alt="Lista de conversas com mensagem cifrada" width="240"> | <img src="prints-teste/publicas/p40-vigia-completa.png" alt="Log da vigia recebendo mensagens com o app fechado" width="240"> |
| 2026-11-16: entrar, com a senha no cofre do Windows | 2026-11-16: lista de conversas | 2026-11-17: a vigia recebendo com o app fechado |
| <img src="prints-teste/publicas/15-figurinha-enviada.png" alt="Figurinha de foto enviada" width="240"> | <img src="prints-teste/publicas/17-isacloud-menu-anexos.png" alt="Menu de anexos do isaCloud" width="240"> | <img src="prints-teste/publicas/18-voz-e-barra-nova.png" alt="Mensagem de voz e barra nova" width="240"> |
| 2026-11-20: figurinha de foto (barra antiga) | Modelo: menu de anexos do isaCloud | 2026-11-21: voz, ✓✓ e a barra nova |
| <img src="prints-teste/publicas/19-omemo-que-nao-abriu.png" alt="Mensagens OMEMO que não abriram e conversa sem o campo de digitar" width="240"> | | |
| 2026-11-22: OMEMO que não abriu e o campo de digitar escondido (corrigidos no pacote 1208) | | |

---

## Em teste

Teste de 2026-11-21: os itens marcados abaixo passaram no Lumia (log 12 e conferência na tela). O que falhou virou as correções a seguir.

- ✅ **Mensagens que chegam com a conexão principal caída entram na conversa** (log 14: `histórico: 1 mensagem(ns) que chegaram sem a conexão principal`): ao reconectar, o histórico do servidor era ignorado nas conversas já carregadas, e o que só a vigia tinha avisado não aparecia no chat. Agora entra o que falta.
- ✅ **Reconexão com a tela bloqueada sem gastar bateria** (log 22, pacote 2239: a noite inteira com a tela bloqueada, a vigia acordou a cada ~60 s sem disparar login a cada minuto): a vigia só antecipa a nova tentativa quando chega mensagem. Antes cada despertar (a cada ~60 s) disparava um login que esgotava em 40 s.
- ✅ **Avisos de cada sala sem comando:** (testado em 2026-11-22 com o pacote 2239) tocar no nome da sala → "Avisos desta sala" troca a cada toque entre só menções, todas e nenhum. O padrão continua em Configurações → Avisos das salas com o app fechado (só menções). O comando /avisos ainda funciona.
- ✅ **Aviso OMEMO "este aparelho existe" uma vez a cada 6 h por contato.** (retirado em 2026-11-29, ver acima) (log 22: nenhum aviso repetido em 12 h e 5 quedas; no log 21 eram 6, 7 e 2 aparelhos avisados a cada queda) A cada reconexão o histórico relido trazia as mesmas mensagens que não abriram e o aviso ia de novo para todos os aparelhos do contato (no log 14, para 6, 7 e 2 aparelhos a cada queda).
- **Repositório público novo: [ReChat](https://github.com/ednelsonsantos/ReChat).** O app continua se chamando RedstoneChat. Os links do app, do README e do tutorial apontam para lá.
- ✅ **Mensagem cifrada que já abriu continua abrindo.** (testado em 2026-11-29 com o pacote 1511, log 30: 3 mensagens cifradas, app fechado, saída durante a carga e carga completa; `3 mensagem(ns) com a chave guardada` e nenhuma falha nova) (pedido de 2026-11-29, depois do relato de mensagens que deixaram de abrir; ver abaixo) O Conversations, o Gajim e o Monal não decifram de novo o que já têm; o Prose decifra o histórico inteiro a cada abertura. O app agora guarda a chave de cada mensagem no momento em que ela abre (`omemo_keys.rs`, sem patch no Prose) e a usa quando o histórico traz a mesma mensagem: mesmo remetente, aparelho e id. Vale também se o app fechar antes de o texto ser gravado. Uma cópia reenviada com outro id continua recusada. Não recupera o que já se perdeu. No log: `OMEMO: N mensagem(ns) com a chave guardada`; a linha de mensagem que não abriu ganhou o remetente e a data.
- ✅ **Dia e hora ao rolar a conversa.** (testado em 2026-11-29 com o pacote 1511; log 30: `data ao rolar: ok`) (pedido de 2026-11-29) Enquanto a conversa rola, o topo mostra o dia e a hora da mensagem de cima (`Ontem • 18:30`) e some pouco depois de parar, como o dia no Gajim e no Conversations. No log: `data ao rolar: ok`.
- ✅ **Figurinha e GIF sem conexão também esperam na fila.** (pedido de 2026-12-15, polimento para o lançamento público) (figurinha validada no log de 15/12, pacote 1215.1924: rede caiu às 19:33:46; figurinha de foto criada e `figurinha guardada sem conexão (1 na fila)` às 19:34:21; a sessão voltou às 19:34:49 e às 19:34:51 `figurinha enviada com o marcador XEP-0449` e `figurinha enviada, saiu da fila`. O GIF que perde a conexão entre baixar e mandar não foi provocado: é raro e usa o mesmo caminho do anexo, já validado) Sem rede, a figurinha dava "sem conexão: a figurinha não foi enviada". Agora ela vai para a fila e aparece na conversa já com a imagem e o relógio; quando a conexão volta, sai sozinha. A figurinha fica na biblioteca, sem cópia. O GIF precisa de rede para a busca, mas se a conexão cair entre baixar e mandar, ele também vai para a fila (como anexo, ou como figurinha, se foi escolhido assim). Com isso, nada que você manda depende de estar conectado na hora. No log: `fila de envio: figurinha guardada sem conexão (N na fila)`; ao voltar, `figurinha enviada, saiu da fila`.
- ✅ **Correção e reação sem conexão também esperam na fila.** (pedido de 2026-12-15) (log de 15/12, pacote 1215.42: a rede caiu às 19:14:04; `correção guardada sem conexão (1 na fila)` às 19:14:31 e `reação guardada sem conexão (2 na fila)` às 19:14:53; a sessão voltou às 19:15:12 com `2 de 2 entregue(s) à conexão`, e às 19:15:13 os dois `correção ou reação confirmada pelo Prose, saiu da fila`) Até aqui, sem rede, corrigir ou reagir dava "sem conexão: … não foi enviada" e se perdia. Agora a correção e a reação vão para a mesma fila (`fila-envio.txt`) e o balão já mostra o texto corrigido ou o emoji, com o relógio no lugar do ✓. Quando a conexão volta, saem na ordem, depois das mensagens novas da fila. Corrigir de novo troca a correção guardada; tocar de novo no mesmo emoji desfaz, sem ir ao servidor. Corrigir uma mensagem que ainda está na fila muda o texto dela. A reação guarda o estado querido (ligada ou desligada), e não a troca: se o app fechar logo depois de mandar, a próxima conexão vê que a mensagem já tem a reação e não a desfaz. Reagir a uma mensagem que ainda não saiu continua pedindo para esperar. No log: `fila de envio: correção guardada sem conexão (N na fila)` ou `reação guardada…`; ao voltar, `N de N entregue(s) à conexão` e `correção ou reação confirmada pelo Prose, saiu da fila`.
- ✅ **Fila de envio sem conexão: o que você manda sem rede aparece com um relógio e sai sozinho quando a conexão volta.** (pedido de 2026-12-14) (texto validado no pacote 2324, log de 14/12: rede caiu às 23:28:49, 3 mensagens às 23:29:04, :08 e :10 com `mensagem guardada sem conexão (1…3 na fila)`; a sessão voltou às 23:29:27 e saiu `3 de 3 entregue(s) à conexão` e os 3 `saiu da fila`; voz e foto também, no mesmo log: guardadas às 23:31:42 e 23:32:12, enviadas às 23:32:48 e 23:32:50 (`voz-….m4a enviado`, `foto-….jpg enviado`)) Até aqui, com o app já sem conexão, o envio era recusado na hora ("sem conexão: a mensagem não foi enviada") e o texto se perdia. Agora texto, mensagem de voz e anexo vão para um arquivo da conta (`fila-envio.txt`, com os anexos em `fila/`, na pasta dela) e aparecem na conversa com um relógio no lugar do ✓. Quando a conexão volta, a fila vai na ordem, já dentro das salas, e o balão com relógio dá lugar ao normal. Vale também se o app for fechado ou o celular reiniciar no meio. "Retirar" num balão com relógio tira ele da fila. Correção, reação, figurinha e GIF continuam pedindo conexão. Como no Conversations. No log: `fila de envio: mensagem guardada sem conexão (N na fila)` (ou `anexo guardado`); ao conectar, `fila de envio: N item(ns) guardado(s) sem conexão; enviando` e `N de N entregue(s) à conexão`; depois, `mensagem registrada pelo Prose, saiu da fila` ou `anexo enviado, saiu da fila`.
  - ✅ (log de 15/12, pacote 2338: texto, voz e foto guardados às 00:08:25, 00:08:48 e 00:09:00 com `(1…3 na fila)`; a sessão voltou às 00:09:11 e saíram `mensagem registrada pelo Prose, saiu da fila` e dois `anexo enviado, saiu da fila`, às 00:09:13 e 00:09:18) **Anexo enviado sai da fila na hora.** (log de 14/12 23:32, pacote 2324: voz e foto foram enviadas, mas sem o `anexo enviado, saiu da fila`) O aviso da sessão traz o nome do envio, sem o prefixo `anexo-` (e a foto reduzida pode virar `.jpg`), e não batia com o arquivo da fila. Os dois ficavam no arquivo até a próxima conexão, que os descartava por não achar mais o arquivo; nada ia em dobro, mas sobrava lixo. Agora a comparação ignora o prefixo e a extensão. No log: `fila de envio: anexo enviado, saiu da fila`.
  - ✅ (log de 14/12, pacote 2324, ver acima: a fila saiu sozinha com a sessão retomada às 23:29:27) **Corrigido: sem relógio quando a rede cai com o app ainda “conectado”.** (log de 14/12, pacote 2310: a rede caiu às 23:16:30, a conexão principal ficou em `retomada sem rede` e as 3 mensagens das 23:17 entraram como enviadas, com ✓, sem passar pela fila) Nesse estado o Prose ainda se diz conectado e aceita a mensagem. Agora texto, citação, voz e anexo só vão direto se o socket estiver de pé; se não, vão para a fila com relógio. Quando a sessão é retomada (sem novo `Online`), a fila sai sozinha. No log: os mesmos `fila de envio: …` de cima.
- ✅ **Mensagens sem confirmação continuam guardadas mesmo se o app for fechado.** (log de 14/12, pacote 2219: 2 mensagens aceitas logo depois de ligar o modo avião, às 22:54:46 e 22:55:01, e app fechado; o `pendentes.txt` ficou com as 2; na abertura seguinte com rede, às 22:56:47, `pendentes: 2 mensagem(ns) nossa(s) sem confirmação, guardada(s) em arquivo`, `conferência no arquivo: … (2 não chegaram a sair)` e `0 mensagem(ns) já tinha(m) chegado, 2 reenviada(s)`; o arquivo sumiu depois da confirmação do servidor) (pedido de 2026-12-14, depois do log 21) No teste do log 21, uma mensagem foi escrita sem rede (13/12 23:35) e o app saiu da tela. O Windows fechou o app antes da volta (o aparelho tem 1 GB), e a lista, que ficava só na memória, se perdeu. Agora cada mensagem nossa entra num arquivo da conta (`pendentes.txt`, na pasta privada dela, junto do banco) assim que o Prose a manda, e sai quando o servidor confirma ou quando o arquivo do servidor mostra que ela chegou. Na abertura seguinte do app, o login confere e reenvia o que faltou, como no item abaixo. Guardadas há mais de 3 dias não vão mais. Sem XEP-0198 no servidor, nada é guardado (não há confirmação). No log, ao abrir: `pendentes: N mensagem(ns) nossa(s) sem confirmação, guardada(s) em arquivo; confiro ao entrar`; depois, as linhas de `conferência no arquivo:` do item abaixo.
- 🧪 **Retomada recusada: o app confere no arquivo do servidor o que mandou e reenvia só o que faltou.** (parte validada no log de 14/12, pacote 2219: o reenvio das que nem chegaram a sair, ver o item acima; falta ver a consulta ao arquivo de uma mensagem que saiu sem confirmação, difícil de provocar porque o servidor confirma em milissegundos) (pedido de 2026-12-08) Quando a retomada dá certo, o servidor diz quantas das nossas recebeu e o app reenvia o resto. Quando ela é recusada (logs 16 e 17: depois de uns 86 min fora), essa conta se perdia, e as mensagens enviadas pouco antes da queda e ainda sem confirmação sumiam. Agora elas ficam guardadas e, no login do zero da mesma conta, o app consulta o arquivo (MAM): o nosso, para as conversas, e o da sala, para as salas, perto da hora do envio. Se a mesma identificação estiver lá, a mensagem chegou; se não estiver, vai de novo com a mesma identificação, e quem recebe descarta repetida. Nas salas, o reenvio espera o app entrar na sala. O que foi escrito sem rede e nem saiu vai direto. O Conversations reenvia sem conferir. Só mensagens (texto, cifradas, reações, retiradas), não digitando nem recibos. Se o app for fechado nesse meio-tempo, a lista se perde (fica na memória). No log: `conexão principal: N mensagem(ns) nossa(s) sem confirmação do servidor; confiro no arquivo ao entrar de novo`; no login seguinte, `conferência no arquivo: N mensagem(ns) da conexão anterior sem confirmação (N não chegaram a sair); consultando o servidor` e `conferência no arquivo: N mensagem(ns) já tinha(m) chegado, N reenviada(s)`.
- ✅ **A conexão principal também retoma a sessão: sair da tela e voltar não entra de novo em tudo.** (log 18, pacote 1757, 08/12: quatro saídas e voltas, de 1 s a 50 s fora, todas com `conexão principal: sessão retomada (XEP-0198) em 610 a 877 ms`; as 2 mensagens que chegaram com o app fora, às 18:59, apareceram na volta, às 19:00:37, com `15 stanza(s) do servidor nos primeiros 5 s`; queda de rede com o app na tela às 19:01:30, `conexão principal caiu (… os error 10054); retomando a sessão`, 5 tentativas `retomada sem rede` e `sessão retomada … 67 s depois de sair` às 19:02:38, sem `evento: Offline`, e a mensagem escrita nesse meio-tempo saiu logo depois, com `evento: Sent`) (pedido de 2026-12-06, depois da vigia validada nas duas contas) Até aqui, sair da tela desligava a conexão do app e a volta era um login do zero: o Prose entrava de novo em todas as salas e recarregava as conversas (log 16: `app de volta à tela: reconectando` às 17:25, 17:27 e 17:34, cada uma com a carga inteira). Agora, quando o servidor aceita guardar a sessão (XEP-0198, pedimos 6 h), sair da tela só **estaciona** a conexão: o app confirma o que já recebeu e fecha o socket sem encerrar a sessão. Na volta ele pede a sessão guardada, o servidor reenvia o que chegou nesse meio-tempo, e as salas e as conversas continuam como estavam. Uma queda com o app na tela (o Windows fecha o socket, ou 8 s sem resposta depois de pedir confirmação) também retoma sozinha, tentando por uns 2 min se faltar rede. Se o servidor não tiver mais a sessão, o app entra do zero na hora, como antes. O tokio-xmpp não faz retomada, então o login (SASL e bind) passou para o `connector.rs`, sem patch no Prose. No log: `conexão principal: sessão retomável ligada (XEP-0198), o servidor guarda por N s` ao entrar; `app fora da tela: conexão estacionada…`; `app de volta à tela: retomando a sessão` e `conexão principal: sessão retomada (XEP-0198) em N ms, N s depois de sair; …`, seguida de `N stanza(s) do servidor nos primeiros 5 s depois de retomar`; numa queda, `conexão principal caiu (…); retomando a sessão`; se não der, `retomada de sessão recusada (…); entrando do zero`.
  - ✅ **Retomada recusada: o app entra do zero sozinho.** (log de 14/12, pacote 2310, 23:15:50: `retomada de sessão recusada (<failed …><item-not-found/>…); entrando do zero`, e o app seguiu normal, com nova retomada às 23:16:14; a recusa veio depois de um login que estourou o tempo, não de 1 h fora, mas o caminho é o mesmo) Pelos logs 16 e 17, o isaCloud recusa a sessão depois de uns 86 min, apesar de anunciar 86400 s. Esperado: `retomada de sessão recusada (…); entrando do zero` e o app entra sozinho, sem ficar travado.
  - ✅ **App fechado de vez: a volta entra do zero, como deve.** (log 18, 19:01:05, por relato: fechado com o botão voltar e depois no X, aberto pela notificação; `memória do aparelho` de novo, ou seja, um processo novo) A sessão estacionada fica no servidor até vencer. Um processo novo carrega tudo do zero de qualquer jeito, então não há o que retomar.
- ✅ **Retomada de sessão ligada também na segunda conta.** (log 16, pacote 2045: das 22:24 de 05/12 às 17:23 de 06/12, 17 quedas da conta 2 e 19 da conta 1, todas com `sessão retomada (XEP-0198), sem entrar de novo nas salas`; depois de algumas vem uma rajada de 33 a 100 KB, contra 222 KB de cada entrada do zero) (pedido de 2026-12-05, depois de validada na primeira: a volta custa poucos KB, contra uns 220 KB de entrar do zero) No log, com a conta 2: `[2] sessão retomável ligada (XEP-0198)` no primeiro login e `[2] sessão retomada (XEP-0198), sem entrar de novo nas salas` nas quedas seguintes.
- ✅ **Mensagens que chegam com a rede fora agora avisam quando a rede volta.** (log de 05/12, pacote 2034, modo avião de novo: `[1] sessão retomada (XEP-0198) …; 4 mensagem(ns) reenviada(s) já aqui` e logo em seguida 4 vezes `vigia: bloco atualizado`, de 6 a 9 não lidas) (teste do modo avião, log de 05/12, pacote 1619: ao voltar a rede, `[1] sessão retomada (XEP-0198) …; 3 mensagem(ns) reenviada(s) já aqui`, mas nenhum aviso nem bloco: quando quem retoma é o gatilho "internet de volta", e não a própria vigia, as mensagens reenviadas eram jogadas fora) Agora esse caminho também avisa. No log, logo depois da retomada: `vigia: bloco atualizado (N não lida(s))`.
- ✅ **Vigia retoma a sessão em vez de entrar do zero (etapa 2, só na primeira conta).** (log de 05/12, pacote 1619: 3 quedas em 1 h 30, as 3 com `sessão retomada (XEP-0198), sem entrar de novo nas salas`; a volta custou 13 KB e 2 KB, contra uns 225 KB de cada entrada do zero; teste do modo avião: o servidor reenviou as 3 mensagens que chegaram com a rede fora, sem repetir as 5 de antes) (o servidor guarda a sessão por 24 h, etapa 1) Como o Conversations, o Gajim e o Monal (XEP-0198): a vigia conta as stanzas que recebe e responde quando o servidor pergunta (`<r/>` → `<a h=…/>`), e a contagem fica no disco a cada despertar. Quando o Windows fecha o socket, ela pede a sessão anterior: o servidor mantém as salas e o status e reenvia o que ela não confirmou, então não vem de novo a lista de quem está em cada sala, e o que chegou com a vigia caída também avisa. Se a retomada for recusada ou a sessão tiver mais de 23 h, entra do zero, como antes. A segunda conta continua como antes, para comparar. No log: `sessão retomável ligada (XEP-0198)` ao entrar; numa queda, `sessão retomada (XEP-0198), sem entrar de novo nas salas; N mensagem(ns) reenviada(s) já aqui` ou `retomada de sessão: recusada (…); entrando do zero`.
- ✅ **O app atende você enquanto carrega as conversas.** (testado em 2026-12-05 com o pacote 1605, conta xmpp.social.br: conectou às 16:07:16 e a mensagem de status saiu às 16:07:19, antes do histórico, que veio até 16:07:32; as reações apareceram na hora) (relatado em 2026-12-05: a reação a uma mensagem da Isa não aparecia e só apareceu depois; log de 05/12) Ao abrir, o app carregava o histórico de todas as conversas e salas, uma por vez, e só depois atendia o que você pedia. Na conta do isaCloud isso levou ~80 s (das 15:54:15 às 15:55:34), 22 s deles numa sala de um servidor que não responde (`brasil@chat.lemmy.eco.br`); as reações feitas nesse tempo só saíram no fim (`evento: Updated` às 15:55:35). Agora o histórico entra numa fila: as conversas particulares primeiro, depois as salas, e entre uma e outra o app atende o que você pede. Uma conversa que não responde em 15 s é deixada para trás. No log: `histórico de <sala>: sem resposta em 15 s, segue sem ele`.
- ✅ **A Isa passou a cifrar para o Lumia na conta do isaCloud.** (log de 05/12: às 15:30:53 e 15:56:00, `OMEMO ligado na conversa com …: a última mensagem veio cifrada`, e as mensagens abriram) As 11 de 02/12 continuam sem abrir: foram cifradas antes de o app dela conhecer o aparelho do Lumia nessa conta.
- ✅ **Vigia: o que cada servidor oferece para retomar a sessão (etapa 1).** (log de 05/12, pacote 1605: nas duas contas, `retomada de sessão (XEP-0198): oferecida, guarda a sessão por 86400 s; CSI sim`, ou seja, o servidor guarda a sessão por 24 h) O Conversations, o Gajim e o Monal retomam a sessão (XEP-0198) quando a conexão cai e não entram de novo nas salas; a vigia entra do zero a cada queda (~50 por dia). Antes de implementar, o app sonda uma vez por conta, numa conexão à parte e sem presença (recurso `RedstoneChat-teste`), se o servidor oferece a retomada e por quanto tempo guarda a sessão. Nada muda na vigia. No log: `vigia N: retomada de sessão (XEP-0198): oferecida, guarda a sessão por N s` (ou `não oferece`).
- ✅ **O cadeado não desliga mais ao enviar.** (testado em 2026-12-05 com o pacote 2145, entre as duas contas do aparelho: ligado às 15:02:12, envio às 15:02:17 sem `OMEMO desligado`; o pacote 2044, às 14:48:04, ainda desligava 3 s depois) (relatado em 2026-12-04; log de 04/12, das 21:34 às 21:37, oito vezes na conversa com um contato do isaCloud: `OMEMO desligado … a última mensagem veio sem cifra` logo depois de cada envio com o cadeado ligado) O Prose grava a cópia do que este aparelho envia sem a marca de cifrada, mesmo quando ela vai com OMEMO, e "o cadeado segue a conversa" lia essa cópia como mensagem sem cifra. Agora a mensagem enviada daqui não muda o cadeado e aparece com o ícone de cifrada se o cadeado estava ligado. As do contato e as dos seus outros aparelhos continuam decidindo. Sem linha nova no log: a prova é não aparecer `OMEMO desligado` depois de `evento: Sent`.
- ✅ **Avisos das salas em Configurações, todas de uma vez ou sala por sala.** (testado em 2026-12-04 com o pacote 2044 na conta xmpp.social.br, log de 04/12: `avisos das salas: nenhum em todas` às 20:49:52, a vigia saiu das 14 salas e voltou a 4, as religadas; a rajada ao entrar nelas caiu de 403 KB para 181 KB. Cada conta tem a sua escolha. Na do isaCloud, às 21:01:30, a vigia passou de 25 salas para 4, as que ficaram ligadas) (pedido de 2026-12-04, depois de medir 30 MB por dia da vigia entrando nas salas) Em Configurações → Avisos das salas com o app fechado: **Desligar em todas** (padrão Nenhum) e **Ligar em todas** (padrão só menções) apagam as escolhas de cada sala; embaixo, a lista das salas mostra os avisos de cada uma, e um toque troca entre menções, todas e nenhum. Sala em Nenhum: a vigia não entra nela. No log: `avisos das salas: nenhum em todas` (ou `só quando citam meu apelido em todas`).
- ✅ **Sair durante a carga: o app termina de desligar antes de ser suspenso.** (log de 04/12, pacote 1603: em 29/11 saiu às 17:09:27, 1 s depois de conectar, e a conexão fechou às 17:09:28; nas 10 saídas de 29/11 a 04/12 ela fechou no mesmo segundo ou no seguinte) (log 31, pacote 1511: saiu às 15:41:09, 1 s depois de conectar, e a conexão só fechou às 15:41:32, depois da volta: o Windows suspendeu o app antes de a etapa em curso acabar) O app agora pede ao Windows até 4 s para terminar. Sem linha nova: `conexão principal encerrada pelo app` deve sair até uns 4 s depois de `app fora da tela`.
- ✅ **Sair da tela logo depois de abrir desliga a conexão na hora.** (confirmado com o pacote 1603, ver acima) (log 27, pacotes 1128 e 1311: às 13:10:48 e 13:57:24 saiu `app fora da tela`, sem o `conexão principal encerrada pelo app` de seguida) O pedido de fim só era lido depois da carga inicial (10 a 16 s). Quem saía nesse meio-tempo ficava com a conexão viva: numa vez o app foi suspenso e ela só caiu 3 min 31 s depois, por ping sem resposta; na outra, a volta abriu uma segunda sessão com a primeira ainda carregando. Agora a carga para antes da próxima etapa ou conversa, e só então a conexão fecha. Havendo mensagem, foto ou outro pedido seu na fila, ele vai antes.
  - O log do histórico diz quantas mensagens são nossas e há quanto tempo chegou a última: `histórico: N mensagem(ns) que chegaram sem a conexão principal, N nossa(s), a última há N s (…)`.
  - ⚠️ **Pacote 1413: não usar.** Nele a conexão fechava no meio da carga (log 28, 14:17:31: `Failed to decrypt message … the client is not connected`, 2 mensagens de uma conversa). Nesse estado o Prose não consegue ler a cópia já decifrada das mensagens OMEMO e grava o texto reserva por cima dela. O usuário relatou em 2026-11-29 mensagens de um contato que abriam e agora mostram o aviso de cifrada. O print do contato e o log 30 mostraram que são as 5 de 20/11, 18:30 e 18:31, que já não abriam **desde 20/11** (o primeiro registro é das 17:44 no relógio do aparelho, que estava 1 h atrasado): elas chegaram ao vivo, o app reabriu 14 min depois e o histórico relido não achou a cópia do texto (`old counter`). Não foi o 1413 que as perdeu. A chave guardada, acima, cobre esse caso para as novas. Corrigido no pacote seguinte: a conexão nunca fecha no meio da decifração do histórico (log 29, pacote 1434: nenhum `client is not connected`; numa saída durante a carga, às 14:37:11, a conexão fechou no mesmo segundo; nas de 14:37:25 e 14:41:05 o processo terminou antes do fim da conversa que carregava).
- ✅ **Changelog dentro do app.** (testado em 2026-11-29 com o pacote 1434; log 29: `changelog aberto no app (184 linhas)`) (relatado em 2026-11-29: o Edge do Lumia é antigo demais e não abre o GitHub) **Ver o changelog**, em Configurações → Sobre, mostra o título de cada item por data, gerado deste arquivo na compilação. Funciona sem internet. No log: `changelog aberto no app (N linhas)`.
- ✅ **Avisos do Gajim com o app fora da tela, com e sem OMEMO.** (testado em 2026-11-29 com o pacote 1413, log 28: as duas mensagens chegaram, às 14:17:41 e 14:17:49, e o aviso foi se atualizando)
- ✅ **Versão, novidades e changelog em Configurações → Sobre o RedstoneChat.** Aparecia sempre "0.1.0"; agora é a versão do pacote instalado (a mesma do nome do appx), com um resumo do que mudou (`apps/redstone-chat/novidades.txt`) e o link para o changelog do repositório público. O pacote público se identifica como tal. No log, ao abrir: `versão 0.1.MMDD.HHMM (interno|publico)`. ✅ a linha do log (log 27: `versão 0.1.1129.1311 (interno)`). O link não abria no Edge do Lumia: virou o changelog dentro do app (acima).
- ✅ **O app não manda mais avisos de OMEMO por conta própria.** Saíram a `[Mensagem automática do RedstoneChat]` e o aviso sem texto "este aparelho existe" (mensagem que não abriu e convite aceito). Conferido no código: o Conversations e o Gajim não mandam nada quando a mensagem não veio para eles; o Monal refaz a sessão em silêncio, só com o aparelho que mandou. O Prose já responde a sessão nova, refaz sessão quebrada e volta para a lista de aparelhos. No balão fica só `🔒 Mensagem cifrada que não abriu neste aparelho.`, e o log traz uma linha por mensagem (antes, uma a cada histórico relido). ✅ no log 27, pacotes 1128 e 1311: nenhuma mensagem automática, e cada mensagem que não abriu saiu uma vez por abertura, mesmo reconectando. (vale também para o 1413, no log 28) Teste com o contato que ainda não conhece este aparelho: feito em 2026-11-29 com o pacote 1511, por relato.
- **README, tutorial e licenças corrigidos.** O README dizia que todas as dependências eram MIT, Apache, ISC ou MPL, mas a libsignal (OMEMO) é AGPL-3.0: o aviso, a lista de dependências (`THIRD-PARTY.md`) e o texto da licença entraram. O README público ensina a baixar ou compilar.
- 🧪 **Pacote para publicar, sem GIF.** (as chaves antigas, que estavam no primeiro appx público, foram revogadas, e o pacote interno usa as novas: log 31, busca na GIPHY e GIF enviado) As chaves GIPHY e KLIPY iam no binário e podiam ser extraídas do appx, e os caminhos do PC também. `scripts\package-uwp.ps1 -Publico` gera um pacote sem as duas coisas e recusa empacotar se achar alguma. Nele, os botões de GIF (clipe e figurinhas) somem; GIFs recebidos e figurinhas continuam. No log: `GIF: pacote sem chaves, busca de GIF escondida`.
- ✅ **Até 2 contas no aparelho** (antes 5). (testado em 2026-11-29 com o pacote 1511, por relato; log 31: segunda conta ligada, `vigia 2: login SCRAM-SHA-256 ok`) Cada conta extra mantém um socket da vigia, com os seus despertares e a rajada de salas a cada reconexão, e o Lumia tem 1 GB de memória. Com 2 salvas, "+ Adicionar outra conta" some. Quem já tinha mais continua com elas, para trocar ou sair. Sem linha nova no log.
- ✅ **Várias contas.** (testado em 2026-11-22 com o pacote 2239) Em "Minha conta" → "Contas neste aparelho": "+ Adicionar outra conta" abre o login (com "Voltar para a conta de antes"), e tocar numa conta da lista põe ela na tela. Até 5 contas.
  - Uma conta fica na tela; a vigia de cada uma continua ligada e avisa com o app fechado ou com outra conta na tela. O aviso diz de qual conta é ("Fulano → conta") e o toque abre a conta e a conversa certas; o bloco soma as não lidas de todas.
  - A conta que já estava no aparelho continua na mesma pasta e na mesma entrada do cofre (nada muda para ela). As novas ficam em `conta-N`, com o cofre `redstone-chat-N`.
  - A tarefa de fundo é uma só, com um socket por conta (o Windows limita as tarefas por app: é o erro `0x80070718`).
  - Corrigido (1º teste): a conta nova herdava o servidor manual da conta de antes e o login ia para o servidor errado ("senha recusada" com a senha certa). Agora "Adicionar outra conta" abre o login limpo. E um login recusado não é mais repetido sozinho ao voltar para o app.
  - 2º teste: com o login limpo a conta nova ainda foi recusada, e o servidor certo já vinha do DNS. Antes, qualquer falha de autenticação virava "senha incorreta". Agora o log diz o motivo do servidor (`login recusado: Fail(NotAuthorized)`, conta desativada, tentativas demais, erro do SASL deste lado) e por onde o login foi (DNS ou servidor manual). Só "not-authorized" aparece como senha incorreta; o resto aparece com o motivo. O log também mostra a data do exe ao abrir, para saber qual pacote está instalado.
  - 3º teste: o servidor continuou respondendo `not-authorized`, e a mesma senha entra no site do provedor. A causa provável é o SASLprep: o servidor e o Gajim normalizam a senha antes do SCRAM, e o tokio-xmpp não normaliza (no código dele está "TODO: SASLprep"). Com acento, espaço especial ou um caractere invisível, a senha do app vira outra no SCRAM. Agora o botão Conectar aplica o SASLprep (RFC 4013) antes do login, e o cofre e a vigia recebem a senha já preparada. O log mostra só o formato da senha: quantos caracteres, quantos fora do ASCII, se há espaço nas pontas e se o SASLprep mudou algo.
  - ✅ 4º teste (log 20): com o SASLprep, voce2@exemplo.org entrou, e a vigia dela ligou junto (`vigia 2: login SCRAM-SHA-256 ok`, 23 salas). Uma tentativa no meio foi recusada com a senha no mesmo formato (20 caracteres, só ASCII), entre duas que entraram: deve ter sido erro de digitação.
  - "Sair desta conta" tira só a conta da tela e passa para a próxima; a tela de login só aparece sem nenhuma conta.
- ✅ **Trocar de conta não aparece mais como queda.** (log 21: as trocas de vaga registram `conexão principal encerrada pelo app`) O Prose usa o mesmo `disconnect` quando o ping fica sem resposta e quando o app encerra a conexão (trocar de conta, sair, fechar o app, nome novo). O log dizia "fechada pelo Prose (ping sem resposta?)" a cada troca, e um aviso falso de queda ia para a sessão que estava saindo. Agora a sessão marca que ela mesma está saindo: o log diz `conexão principal encerrada pelo app` e nenhum aviso de queda é enviado. A queda de verdade continua como antes (`… ping sem resposta; avisando para entrar de novo`).
- ✅ **Vigia sem `0x80090330` ao entrar nas salas.** (log 21: `rajada de 715 KB em 94 leituras`, sem queda) (log 20: 12 quedas, todas logo depois de `salas acompanhadas`, no meio de 650 a 800 KB de presenças da conta com 23 salas) Cada despertar lia no máximo 21 blocos e parava na primeira pausa de 300 ms. Numa rajada, as duas coisas cortavam a leitura no meio: devolver o socket ao Windows com dados chegando, ou cancelar a leitura pendente. Às vezes o corte pegava um registro TLS pela metade e o Schannel não decifrava mais nada. A vigia entrava de novo, nas mesmas salas, e vinha outra rajada. Agora, passando de 32 KB, o despertar lê até o servidor ficar quieto por 2 s (no máximo 15 s). No log: `vigia: rajada de N KB em M leituras (T ms)`. Mensagens comuns continuam com o despertar curto de antes.
- ✅ **Mensagem cifrada que não abriu: um aviso por conversa e mensagem automática.** (retirado em 2026-11-29, ver acima) (testado em 2026-11-25 com o pacote 1844) (log 23 e print de 2026-11-22: na conversa com a Bia, cada mensagem que não abriu repetia o texto longo; o aviso sem texto mandado aos 9 aparelhos dela não bastou, e as mensagens só passaram a abrir depois que o Lumia mandou uma)
  - A primeira mensagem que não abriu na conversa mostra a explicação; as outras mostram só `🔒 Mensagem cifrada que não abriu neste aparelho.`
  - Mensagem de contato: o app manda uma mensagem cifrada de verdade (`[Mensagem automática do RedstoneChat] …`), que cria a sessão com os aparelhos dele, como acontece quando você responde. No máximo uma por contato a cada 6 h, mesmo fechando o app, e só por mensagem das últimas 24 h. No log: `OMEMO: mensagem automática para <contato>`.
  - Mensagem sua mandada de outro aparelho (no print, os balões vermelhos com ✓): o texto agora diz isso, e o aviso vai para os seus outros aparelhos (antes só os do contato eram avisados).
- ✅ **O cadeado segue a conversa.** (testado em 2026-11-25 com o pacote 1844) Numa conversa particular, a última mensagem decide: veio cifrada (do contato ou de outro aparelho seu), o OMEMO liga; veio sem cifra, desliga. Assim, ligar ou desligar no Gajim ou no Conversations vale também aqui depois da próxima mensagem. Tocar no cadeado continua valendo até a próxima mensagem de outro aparelho. Salas não mudam. No log: `OMEMO ligado na conversa com <contato>: a última mensagem veio cifrada`.
- ✅ **Várias contas só com 1 GB de RAM ou mais.** (log 25: `memória do aparelho: 921 MB (várias contas: sim)`) Cada conta tem a sua vigia (a sessão do Prose é só a da conta na tela), e num aparelho de 512 MB (Lumia 435, 530, 532…) o Windows fecharia o app por falta de memória. O app lê a memória do aparelho ao abrir (`memória do aparelho: N MB (várias contas: sim|não)`); abaixo de 700 MB (um aparelho de 1 GB informa um pouco menos que 1024), a seção "Contas neste aparelho" e o "+ Adicionar outra conta" somem, e só a conta na tela tem vigia. Se o aparelho já tinha mais de uma conta salva, a lista continua (para trocar ou sair), sem o botão de adicionar.
- ✅ **Conexão volta na hora ao retomar o celular.** (log 26, pacote 2041: 4 de 4 vezes, `app ativado com a conexão caída` e online 1 a 2 s depois) (log 24, pacote 1244, de 22 a 25/11: as mensagens só chegavam quando o app era aberto de novo) O Lumia diz que o app continua na tela com o celular bloqueado, então a conexão principal ficou tentando a noite toda com a rede bloqueada (315 logins esgotados) e a espera entre tentativas chegou a 10 min. Ao desbloquear, o app continuava nessa espera. E, desde o pacote 1208, o app não registrou nenhuma vez que saiu ou voltou para a tela (no 2239 registrava).
  - O app agora usa os eventos da janela do Windows: **ativada** (voltou para o app ou desbloqueou o celular) e **visibilidade** (saiu ou voltou para a tela). Ativada com a conexão caída, ele tenta na hora; no log, `app ativado com a conexão caída: tentando agora`.
  - A conferência das margens a cada segundo (do pacote 1208), suspeita de atrapalhar a detecção da saída da tela, saiu. As margens agora seguem o evento do Windows de área visível (barra de navegação aparecendo ou sumindo), além da ativação, da troca de conta e da volta para a tela.
  - ✅ (log 27, com ela desligada: saiu e voltou 10 vezes, online em 1 a 2 s) `app fora da tela` e `app de volta à tela` não aparecem no log 26 porque **Conexão com o app fechado** estava ligada (confirmado em 2026-11-29): com ela o app não desconecta ao sair da tela, e daí as 313 novas tentativas em 2 dias e meio. A suspeita sobre a conferência das margens (pacote 1208) fica sem prova.
- ✅ **Log diz de qual conversa vieram as mensagens que chegaram sem a conexão principal.** (log 25: `histórico: 4 mensagem(ns) … (conversa com …)`) (log 24: 59 mensagens chegaram de uma vez ao abrir o app, e não dava para saber se eram de salas ou de conversas particulares) Agora: `histórico: N mensagem(ns) que chegaram sem a conexão principal (sala … | conversa com …)`.
- ✅ **Campo de digitar não some mais atrás da barra de navegação.** (testado em 2026-11-25 com o pacote 1844) (print de 2026-11-22, pacote 2239: depois de trocar de conta pelo aviso e voltar, a conversa aparecia sem o campo de digitar) A barra de botões do Windows na tela pode aparecer ou sumir sem mudar o tamanho da janela; o app só recalculava a margem de baixo quando a janela mudava de tamanho ou o teclado abria, e a barra cobria o campo. Agora a margem é conferida a cada segundo, ao trocar de conta e ao voltar para a tela. Quando corrige, o log diz `tela: margens ajustadas à área visível (embaixo N)`; se o problema voltar sem essa linha, a causa é outra.
- ✅ **Emojis novos não aparecem mais como dois quadrados.** (testado em 2026-11-25 com o pacote 1844) (relatado em 2026-11-22: 🥰 na conversa com Ana) A fonte de emoji do Windows 10 Mobile 1703 vai até o Unicode 9 (2016); 🥰 é do Unicode 11, e o aparelho desenha cada metade do par UTF-16 como um quadrado. Na hora de mostrar (balão, citação, reações, listas, avisos e bloco), os emojis novos mais usados viram um parecido que o aparelho tem: 🥰 e 🤩 → 😍, 🥳 → 🎉, 🥺 e 🥹 → 😢, 🤪 → 😜, 🫶 e os corações novos → ❤, 🤌 → 👌, entre cerca de 40. A mensagem guardada e a enviada continuam com o emoji original. Um emoji novo fora da tabela continua como quadrado.
- ✅ **Bloquear contato (XEP-0191).** (testado em 2026-11-25 com o pacote 1844) Toque no nome no topo da conversa → **Bloquear** (toque de novo para confirmar). O bloqueio fica no servidor: a pessoa não consegue mais mandar mensagem nem ver quando você está online, e vale também no Gajim e no Conversations. A conversa sai da lista. Para desbloquear, o mesmo botão vira **Desbloquear**. Configurações → **Bloqueados** mostra a lista. No log: `bloqueados: N` ao conectar e `bloqueio: bloquear <endereço>: ok`.
- ✅ **Mensagens de desconhecidos ficam em CONVITES.** (testado em 2026-11-25 com o pacote 1844) Conversa com quem não está nos seus contatos, nunca recebeu resposta sua e não foi aceita não aparece em CONVERSAS, não avisa e não conta como não lida. Ela vai para a guia CONVITES, com as 3 primeiras linhas da última mensagem. **Aceitar** leva a conversa para CONVERSAS; **Recusar** bloqueia quem mandou. Responder pelo app (ou por outro aparelho) também conta como aceitar. A vigia também não avisa dessas mensagens com o app fechado: ela lê a lista de quem pode avisar (contatos, aceitos e quem você já respondeu); no log, `vigia: N mensagem(ns) de desconhecido sem aviso`. Salas e pedidos de presença continuam avisando como antes.
- ✅ **`código` entre crases aparece em letra de máquina.** (testado em 2026-11-29 com o pacote 1511, por relato) (relatado em 2026-11-25, pacote 1844: o `código` saía igual ao resto do texto; negrito e itálico funcionavam) O texto já era reconhecido, e a suspeita (não confirmada no aparelho) é que a Consolas pedida não exista no Windows 10 Mobile e ele caia na fonte normal. Agora pede a Consolas e, sem ela, a Courier New.
- ✅ **Formatação nas mensagens (XEP-0393).** (testado em 2026-11-25 com o pacote 1844) `*negrito*`, `_itálico_`, `` `código` `` e blocos entre linhas ` ``` ` aparecem formatados no balão e na citação, como no Gajim e no Conversations (antes vinham crus, inclusive na boas-vindas do isacloud). Só formata quando o sinal abre depois de espaço e fecha colado no texto: `2*3*4` e `nome_de_arquivo` ficam como estão. O `~riscado~` continua com os tis: o Windows 10 Mobile 1703 não tem riscado no texto (veio no 1709).
- ✅ **App não fecha mais ao trocar de conta.** (testado em 2026-11-22 com o pacote 2239) (log 21: `PANIC … main.rs:4414 RefCell already mutably borrowed`, logo depois de `conta na tela: vaga 1`) A troca remonta as listas com o estado emprestado para escrita, e trocar os itens de uma lista XAML dispara a seleção na hora. O toque na lista tentava ler o estado ocupado e o app caía. Agora os toques nas listas de conversas, contatos, salas e busca de salas ignoram o evento quando o estado está ocupado (é a lista sendo remontada, não um toque).
- ✅ **Nome novo vale nas salas na hora.** (testado em 2026-11-22 com o pacote 2239) Nas salas o apelido é o nome do perfil (o Prose escolhe ao entrar e não troca numa sala já aberta). Ao salvar o nome em "Minha conta", o app reconecta em 5 s e entra de novo nas salas com o nome novo.
- ✅ **Mensagem de status.** (testado em 2026-11-22 com o pacote 2239) Em "Minha conta", embaixo do status: o texto aparece embaixo do seu nome no Gajim e no Conversations, também nas salas. O Prose não manda texto na presença, então o app manda logo depois da dele, com o mesmo status e a mesma assinatura do cliente (caps); a vigia anuncia o mesmo texto. As mensagens de status dos contatos ainda não aparecem aqui (o Prose não guarda).
- ✅ **Log mais leve:** (log 22: 64 linhas de erro do Prose em 12 h, nenhuma repetida; antes eram centenas a cada reconexão) cada erro do Prose entra uma vez só. A cada reconexão ele repetia centenas de linhas iguais (OMEMO de mensagens antigas, salas que não reconectaram).
- ✅ **Horário de verão antigo no Windows 10 Mobile** (resolvido em 2026-11-21: fuso trocado para "Cayenne, Fortaleza" e hora acertada à mão): o Lumia está em UTC−2 (regra de horário de verão do Brasil, abolida em 2019). Com o relógio acertado à mão, as mensagens com hora do servidor aparecem 1 h adiantadas. A correção é no aparelho, não no app: a hora automática não atualiza pelo Wi-Fi (só pelo chip), então a hora fica manual, e o fuso deve ser um sem horário de verão, "(UTC-03:00) Salvador" ou "Cayenne, Fortaleza", em vez de "Brasília".

- ✅ **Retirar também no Gajim e no Conversations.** (testado em 2026-11-21: o Gajim mostrou "Esta mensagem foi retirada") O Prose retira no formato antigo (`<apply-to>` com `urn:xmpp:message-retract:0`), que o Gajim não reconhece e mostra como texto. O conector (`connector.rs`) agora põe o formato atual (`<retract id=… xmlns='urn:xmpp:message-retract:1'/>`) no mesmo stanza e marca o texto reserva como reserva desse formato. No caminho inverso, a retirada no formato atual vinda de outro app ganha o antigo para o Prose apagar a mensagem aqui (também em cópias e no histórico). No log: `retirada enviada nos dois formatos` e `retirada no formato novo … convertida`.
- ✅ **Responder com GIF, figurinha, foto ou voz.** (testado em 2026-11-21: no Gajim a citação aparece logo acima do GIF) Antes, a mídia ia sem a citação e a faixa "Respondendo a" ficava aberta. A mídia vai sozinha na mensagem (é assim que os outros apps a mostram), então a citação `> trecho` segue logo antes, numa mensagem só dela, e a faixa fecha. No RedstoneChat as duas aparecem num balão só (citação no topo da mídia), quando a citação vem da mesma pessoa até 2 min antes; nos outros apps continuam duas mensagens, como eles já mostravam certo.
- ✅ **Links tocáveis.** Endereços no texto do balão e na citação de uma resposta viram link (azul) e abrem no navegador; tocar na prévia do link também abre a página. Só endereços que o Windows aceita viram link, para um endereço estranho não estragar o balão. Quebras de linha do texto passam a aparecer.
- ✅ **App fechando sozinho (PANIC no deadpool) corrigido.** No log 14, nenhum PANIC em mais de 3 h com o pacote novo (os dois do arquivo são da versão antiga). Cada conexão criava o seu runtime do tokio e o derrubava ao cair; a derrubada cancelava tarefas do banco (deadpool/SQLite) ainda na fila, o deadpool entrava em pânico (`JoinError::Cancelled`) e, com `panic = "abort"`, o app fechava. Aconteceu duas vezes no log de 21/11, sempre no fim de uma conexão. Agora há um runtime só para o processo, reaproveitado a cada reconexão.
- ✅ **Avisos com a tela bloqueada.** (log 14: `vigia: bloco atualizado` com a tela bloqueada e `aberto pela notificação`) O Lumia continua dizendo que a janela está visível com a tela bloqueada. A vigia deixava o aviso para o app ("app na tela") mesmo com a conexão principal caída, e ninguém avisava. Agora a vigia só deixa o aviso com o app se ele estiver na tela **e** conectado (`vigia: app na tela e conectado, …`).
- ✅ **Conexão principal sem gastar bateria com a rede bloqueada.** (log 22: a espera dobrou 10, 20, 40… até 600 s e ficou em uma tentativa a cada ~11 min, em vez de a cada 2 min) Com a tela apagada ela tentava entrar de 2 em 2 minutos por horas (`login: tempo esgotado (40 s)`) e só conseguia quando a vigia era acordada, o único momento em que o Windows libera a rede. Agora a espera dobra a cada falha (5 s, 10 s, 20 s… até 10 min; no log: `nova tentativa em N s`) e, quando a vigia acorda, a conexão principal tenta na hora.
- ✅ **Vigia: um despertar por vez no socket.** (log 14: nenhum `0x80090330` duplicado com o pacote novo) Com o app aberto, dois despertares chegavam juntos e cada um lia metade dos registros TLS: `0x80090330` duas vezes no mesmo segundo e um login a mais logo depois de abrir. Agora o segundo espera o primeiro (`vigia: outro despertar já está lendo`).
- ✅ **Vigia: nova tentativa logo depois da queda.** (log 14: depois das quedas a vigia voltou a entrar logo em seguida) Quando o TCP falhava na hora (`ConnectAsync 0x800005B4`, rede ainda dormindo), a vigia só voltava no gatilho de 15 min. Agora tenta de novo 8 s depois, no mesmo despertar.
- ✅ **`0x80070718` depois de instalar** (log 14: `registro fica com o app que está abrindo (0x80070718, sem problema)`) passou a ser explicado no log: o gatilho "app atualizado" e o app que está abrindo registram a tarefa juntos, e o do app vale.
- ✅ **Vigia baixa ~400 KB a cada reconexão: resolvido pela retomada de sessão.** (log de 15/12, pacotes 2324 a 1215.42, 1 conta: em quase 21 h, 77 voltas com média de 8,5 KB e 8 entradas do zero de 70 a 150 KB, quando o servidor descarta a sessão; uns 1,4 MB no total, contra uns 30 MB por dia antes) Registro do problema antigo: (medido de 29/11 a 04/12 com 2 contas, pacote 1603: 149 MB em 5 dias, uns 30 MB por dia, dois terços da conta com 23 salas; o Windows fecha o socket a cada ~22 min, 259 quedas) (presenças de quem está nas 12 salas acompanhadas; o histórico já vem desligado). Com as quedas da noite, alguns MB por dia. Salas com avisos "nenhum" ficam de fora: vale escolher `/avisos menções` ou `nenhum` nas salas grandes.

- ✅ **Barra de digitar mais limpa, como no isaCloud.** O clipe fica dentro do campo e abre um painel em grade: Foto ou arquivo, Câmera, Figurinhas, GIF e Figurinha de foto. Ao lado, o microfone vira ➤ quando há texto. Voltar fecha o painel.

  ✅ Testado no Lumia em 2026-11-21: voz cifrada e sem cifra, ✓✓ azul de leitura, figurinha de foto e GIF.

  <img src="prints-teste/publicas/18-voz-e-barra-nova.png" alt="Barra nova com o clipe no campo e mensagem de voz tocando" width="240"> <img src="prints-teste/publicas/17-isacloud-menu-anexos.png" alt="Referência: menu de anexos do isaCloud no Android" width="240"> <img src="prints-teste/publicas/15-figurinha-enviada.png" alt="Figurinha de foto enviada pela barra antiga" width="240">

  Da esquerda para a direita: a barra nova com a voz tocando, o menu de anexos do isaCloud que serviu de modelo e a figurinha de foto enviada ainda com a barra antiga (4 ícones, apertada).

- ✅ **Horário igual ao do celular.** O fuso vem do calendário do Windows (Windows.Globalization.Calendar); o chrono, que consulta GetTimeZoneInformationForYear, podia cair em UTC no Windows 10 Mobile. O log registra os dois na primeira vez (`fuso: ...`). No teste: `fuso: calendário do Windows -120 min, chrono -120 min`, hora conferida no relógio.

- ✅ **Mensagem de voz, como no Gajim e no Conversations (M4A/AAC).** Microfone na barra de baixo: toca para gravar, ➤ envia, Cancelar descarta (até 5 min). O Windows pede permissão do microfone uma vez.
  - Recebida (também cifrada com OMEMO): tocador do Windows no balão (tocar, pausar, avançar). Listas e avisos dizem "🎤 Mensagem de voz".
- ✅ **Figurinha de foto:** na tela de figurinhas, "+ Com foto" recorta o centro em quadrado e cria o PNG 512×512 com margem transparente (foto girada pela EXIF).
- ✅ **Aviso de leitura (XEP-0333):** nossas mensagens mostram ✓ enviada, ✓✓ entregue e ✓✓ azul lida; ao ler uma conversa particular, quem mandou recebe o "lido". Interruptor em Configurações → Conversas.
- ✅ **Editar mensagem enviada (XEP-0308):** segurar → ⋯ → Editar (só texto seu). O balão mostra "editada".
- ✅ **Procurar na conversa:** lupa no topo da conversa; mostra só as mensagens com o termo (das já carregadas).
- ✅ **Silenciar conversa ou sala:** tocar no nome da conversa → "Silenciar avisos desta conversa" (vale com o app aberto e fechado; o bloco continua contando).
- ✅ **Menções nas salas:** digitar @ sugere quem está na sala; tocar completa o apelido.
- ✅ **Prévia de links:** título, descrição e foto da página embaixo da mensagem (lê só os primeiros 256 KB da página; fica salva no aparelho). Interruptor em Configurações → Conversas.

- ✅ **Seletor de GIF (GIPHY e KLIPY), como no isaCloud.** Na tela de figurinhas, o botão **GIF** abre os GIFs "em alta" e a busca.
  - O botão do provedor troca GIPHY ↔ KLIPY (a escolha fica guardada). Provedor sem chave no pacote não aparece.
  - Toque envia o GIF (a primeira versão de até 2 MB). Com **Figurinha** ligado (desliga a cada abertura), vai a menor versão animada, salva nas figurinhas e enviada como figurinha.
  - Por causa do limite de 100 chamadas/hora: "em alta" salvo no aparelho (1 h GIPHY, 6 h KLIPY) e embaralhado a cada abertura; busca só ao tocar na lupa; até 3 páginas ("Mais").
  - As chaves entram no pacote na compilação (build.rs, de `apis-key.txt`, fora do git). O log nunca mostra chave, endereço da API nem o termo buscado (linhas `GIF cache:`).
  - Mais espaço para botões e listas no `lumia-app` (96 cliques e 12 listas por app).

- ✅ **Biblioteca e envio de figurinhas.** Botão de carinha no campo de texto abre as figurinhas deste aparelho; tocar envia, como no isaCloud.
  - Segurar uma figurinha recebida → "Salvar figurinha" (sem duplicar, pelo sha256; formato pelos bytes, PNG ou GIF).
  - ☆ marca favoritas (ficam primeiro) e a lixeira apaga da biblioteca.
  - O envio vai como está (sem virar JPEG, GIF continua animado), com o marcador `<sticker/>` posto pelo conector no stanza externo, também com OMEMO.
  - Pasta `Figurinhas` com `index.json` no mesmo formato do iOS e do Android.

- ✅ **Figurinhas recebidas (XEP-0449), como no isaCloud iOS e Android.** Mensagem com o marcador `<sticker/>` aparece sem balão, num quadrado de 128 px com a imagem inteira; GIF anima. Com e sem OMEMO.
  - O conector anota o marcador (o Prose não guarda) pelo endereço e pelo id da mensagem; com OMEMO a ligação é pelo id, lido do banco do Prose.
  - Lista de conversas, avisos e bloco dizem "🎭 Figurinha" em vez do endereço (também com o app fechado, na vigia, em texto claro).
  - Figurinha que chegou antes desta versão continua como foto comum (o marcador não foi anotado).

- ✅ **Reconexão quando a rede cai sem aviso.** Quando o servidor parava de responder ao ping, o Prose fechava a conexão principal sem avisar: o app continuava "online", mensagens e status falhavam com "Client is disconnected" e só voltava fechando e abrindo o app.
  - Agora o conector avisa o fim da conexão e o app entra de novo sozinho. No log: `conexão principal fechada pelo Prose (ping sem resposta?)`.
  - As tarefas de cada conexão (leitura, ping e prazos) param quando ela acaba. Antes ficavam vivas e cada reconexão somava mais um ping.

- ✅ **OMEMO ligado por padrão, como no Conversations.** Toda conversa particular com quem publica aparelhos OMEMO passa a ficar cifrada: as novas, as que chegam de outra pessoa e as que já existiam.
  - Mexer no cadeado da conversa fica valendo: o padrão não liga de novo uma conversa que você desligou.
  - Contato sem aparelhos OMEMO fica sem criptografia (cifrar impediria o envio).
  - Nas Configurações, "Criptografia OMEMO" desligado volta ao comportamento antigo.
- ✅ **"Este aparelho existe" confirmado no teste:** o log mostrou o aviso indo para os aparelhos de três contatos e as mensagens seguintes abrindo.

- ✅ **"Este aparelho existe" (OMEMO), como no Conversations.** Mensagem cifrada sem texto (KeyTransport) para todos os aparelhos do contato; o app dele (visto com o Monal/iOS) passa a cifrar para este aparelho sem você precisar responder.
  - Quando: ao aceitar um convite e quando chega uma mensagem de conversa que não veio para este aparelho (só das últimas 24 h, uma vez por contato a cada conexão).
  - Sem sessão com o aparelho, busca o pacote de chaves dele e abre uma, com o serviço Signal do próprio Prose; aparelho marcado como não confiável fica de fora.
  - No log: `OMEMO: avisei N aparelho(s) de … que este aparelho existe`. A mensagem que já veio sem chave continua sem abrir (precisa ser reenviada).

- ✅ **Aviso de mensagem cifrada que não abriu, mais certo.** Depois de remover e adicionar de novo um contato, a primeira mensagem dele (Monal/iOS) não veio cifrada para este aparelho: o app dele ainda não conhecia o aparelho. Responder qualquer coisa resolve as seguintes. O aviso agora diz isso, em vez de mandar primeiro conferir a confiança.

- ✅ **Convites (pedidos para adicionar você).**
  - Guia **CONVITES** nas listas, que só aparece enquanto há pedido pendente: toque no convite e em **Aceitar** ou **Recusar**.
  - Com uma conversa aberta, o pedido continua na faixa do topo (antes ela aparecia em qualquer tela).
  - Com o app fechado, a vigia agora avisa o pedido ("Quer adicionar você aos contatos"). Antes ela ignorava a presença `subscribe` e o pedido só era visto ao abrir o app. Um aviso por pessoa (o servidor reenvia o pedido a cada conexão); respondido no app, um pedido novo da mesma pessoa volta a avisar.

- ✅ **Remover contato e sair de sala pela tela.** Antes, sair de sala só existia pelos comandos `/sair` e `/esquecer`, e remover contato não existia.
  - Tocar na foto do topo da conversa abre os dados. Embaixo deles agora há botões.
  - Sala: **Sair da sala** (continua salva, sem entrar sozinha) e **Sair e esquecer a sala** (sai da lista salva).
  - Contato: **Remover contato** tira da lista (Prose `remove_contact`) e fecha a conversa. Quem não está na lista tem **Fechar esta conversa**.
  - O primeiro toque pede confirmação ("toque de novo para confirmar"), o segundo faz.

- ✅ **Encaminhar mensagem para outra conversa.**
  - No menu da mensagem (segurar, depois ⋯), **Encaminhar** abre o painel "Encaminhar para": conversas recentes primeiro, depois contatos e salas, com busca.
  - Tocar no destino envia e abre a conversa de destino.
  - Texto vai igual, sem cabeçalho, como no Conversations (o Prose não envia o XEP-0297). Citações ganham a linha em branco que o Markdown do Prose precisa.
  - Foto ou arquivo comum: o link vai de novo.
  - Arquivo cifrado (`aesgcm://`): o link não é reenviado, porque ele leva a chave. O arquivo aberto (do cache, ou baixado e decifrado na hora) vai como anexo novo, cifrado se o destino tiver OMEMO.
  - Mensagem OMEMO que não abriu neste aparelho não tem a opção.

- ✅ **Segurar em cima de uma mensagem abre a barra do Gajim.**
  - A barra fica embaixo da conversa: 👍 ❤️ 😂, ☺+ (mais seis emojis), ↩ Responder e ⋯ (Copiar, Retirar e Fechar).
  - O toque é achado pelo evento Holding (e RightTapped, para mouse no Continuum) na lista de mensagens. O app sobe pela árvore visual até o balão `msgN`.
  - As interfaces e as posições foram conferidas nos headers do SDK.
- ✅ **Reações (XEP-0444).**
  - Enviadas pelo Prose (`toggle_reaction_to_message`).
  - Aparecem embaixo do balão com emoji e contagem, com borda vermelha quando uma delas é sua.
  - Chegam pelo evento `MessagesUpdated`.
- ✅ **Responder.**
  - Aparece a faixa "Respondendo a Fulano: trecho" acima do campo, com X para cancelar. (Com GIF a citação não ia: correção no topo.)
  - A mensagem vai com a citação `> trecho` (XEP-0393), porque o Prose não envia a resposta XEP-0461.
  - Respostas recebidas (XEP-0461 ou linhas `>`) aparecem como bloco citado no topo do balão.
- ✅ **Copiar** para a área de transferência do Windows. O texto dos balões deixou de ser selecionável, porque segurar abre o menu.
- ✅ **Retirar** (formato do Gajim confirmado em 2026-11-21; ver o topo) as suas mensagens (apagar para todos, XEP-0424). As retiradas somem da conversa pelo evento `MessagesDeleted`.
  - No teste de 2026-11-21 sumiu no Lumia, mas o Gajim mostrou "This person attempted to retract a previous message, but it's unsupported by your client.": o Prose manda o formato antigo (`urn:xmpp:message-retract:0`). Correção em teste no topo desta seção.
- ✅ **Voltar do aparelho** fecha o menu.
- ✅ **Reação não recarrega mais a conversa.** O evento `MessagesUpdated` troca só o balão da mensagem (`Items.SetAt` no item `msgN`). Antes, a conversa inteira era redesenhada e voltava para o fim a cada reação. Visto no Lumia.
- ✅ **Bloco com o app fechado.** O log mostra `vigia: bloco atualizado (1 … 15 não lida(s))` a cada mensagem, e o toque no bloco abre a conversa. Testado no Lumia.
- ✅ Testado no Lumia: o toast abre a conversa certa com o app fechado.
- ✅ **Resposta chegava quebrada para quem recebe.**
  - Causa: o Prose lê o texto como Markdown. Em `> trecho\nresposta`, a resposta vira continuação da citação, e o texto enviado saía `> trecho\n> resposta\n>`. O outro cliente mostrava tudo como citação.
  - Agora vai uma linha em branco depois da citação. A conversão foi conferida rodando o conversor do Prose: sai `> trecho\n> \nresposta`.
- ✅ **Mensagem OMEMO que não abre neste aparelho.**
  - Visto no Lumia: com o contato usando dois clientes com OMEMO, as mensagens de um abrem e as do outro aparecem como texto reserva ("I sent you an OMEMO encrypted message…").
  - O Prose, quando não consegue decifrar, mostra o texto reserva que vem junto. O motivo ficava só no log interno dele, que o app não gravava.
  - Agora os avisos e erros do Prose vão para o log (`prose: …`, por exemplo "The message was not encrypted for this device"), e o balão mostra um aviso em português no lugar do texto reserva.
  - ~~Causa: confiança no cliente de iOS.~~ O log com os erros do Prose mostrou outra causa (abaixo).
  - ✅ **Causa real: `prekey="0"`.** O Monal e os clientes de iOS e macOS feitos a partir dele marcam as chaves OMEMO com `prekey="0"`/`"1"`. O xmpp-parsers 0.21 do Prose só aceita `true`/`false` (conferido rodando o parser: `"0"` dá "provided string was not `true` or `false`"). Ele descartava o `<encrypted>` inteiro, e a mensagem sumia sem nem chegar a ser decifrada: no log, centenas de `Failed to parse message payload` vindos de `isaCloud-iOS` e `Monal-macOS`.
  - Correção no nosso conector (`connector.rs`), sem mexer no Prose: antes de o Prose ler, cada `<key>` do OMEMO com `prekey="0"`/`"1"` vira `false`/`true`, também dentro de cópias (carbons) e do histórico (MAM). O log registra uma vez `OMEMO: prekey="0"/"1" … trocado`.
  - Do lado do RedstoneChat não há bloqueio: os aparelhos "ainda não decidido" recebem as nossas mensagens cifradas e as deles abrem, porque o Prose trata "não decidido" como confiável (`is_trusted_or_undecided`). O Prose não tem como marcar confiança, só mostra.

---

## 2026-11-22

Os detalhes e o resultado de cada teste estão em **Em teste**, acima.

- Formatação nas mensagens (`cbc0601`).
- Bloquear contato e mensagens de desconhecidos em CONVITES (`b2ba1e4`).
- Emojis novos trocados por um parecido que o Lumia desenha (`7d323f6`).
- Campo de digitar não some atrás da barra de navegação (`31a3b1a`).
- OMEMO: um aviso por conversa, mensagem automática que cria a sessão, aviso aos seus outros aparelhos e cadeado que segue a conversa (`cd73d34`).
- O texto de *Configurações > Criptografia OMEMO* passou a explicar o cadeado que segue a conversa (antes dizia que a escolha manual ficava valendo para sempre).
- Log 22 (pacote 2239) confirmou a reconexão e a espera crescente com a tela bloqueada, o aviso OMEMO a cada 6 h e o log mais leve (`5924566`).

### Documentação

- **Tutorial de uso** em [docs/tutorial.md](docs/tutorial.md): instalar, entrar, listas, conversa, anexos, menu da mensagem, dados da conversa, salas, convites, OMEMO, várias contas, configurações, avisos com o app fechado, comandos e problemas comuns.
- **README** com a situação de hoje, o link para o tutorial, as chaves de GIF, a VCLibs só na primeira instalação e o log.
- **ROADMAP** com o que está pronto e o que fica para depois dos testes finais (`eb889e0`).

## 2026-11-21

- Runtime único do tokio (fim do PANIC do deadpool), avisos com a tela bloqueada e espera crescente na reconexão (`27bf592`).
- Mensagens recebidas com a conexão principal caída entram na conversa ao reconectar; a vigia só antecipa a reconexão quando chega mensagem (`aba87d6`).
- Retirar no formato atual (Gajim), citação junto da mídia e links tocáveis (`897c6ec`, `5582f81`).
- Barra de digitar como no isaCloud, com o painel de anexos em grade (`0aa51dd`).
- Aviso OMEMO "este aparelho existe" no máximo a cada 6 h por contato; erros repetidos do Prose entram no log uma vez só (`3ffbcf8`).
- Avisos de cada sala no painel de dados (`2496043`).
- Mensagem de status (`c0f84dd`) e nome novo valendo nas salas na hora (`7b8a993`).
- Várias contas (`d987337`), com as correções do login da conta nova: servidor manual limpo, motivo da recusa e SASLprep (`47ba2b3`, `7db93fa`, `7958a41`).
- Trocar de conta não aparece mais como queda, e a vigia lê a rajada das salas até o fim (`f3bb0be`).
- O app não fecha mais ao trocar de conta (`f25658d`).
- Prints dos testes no git, com contas, contatos e IP trocados por dados fictícios (`d473e1e`, `5ad6e62`).
- Horário do Lumia: hora manual e fuso sem horário de verão (`61c3cb6`, `53aaeed`).

## 2026-11-20 (noite)

Testado no Lumia: a rajada de mensagens vira um toast com a contagem e um som só, o toque no bloco e no toast abre a conversa, a conversa abre na última mensagem e a mesma palavra repetida aparece todas as vezes.

- ✅ **Bloco abre a conversa da mensagem.**
  - No toque no bloco, o argumento não vem em `Arguments`: vem em `TileActivatedInfo.RecentlyShownNotifications`, e a primeira notificação da lista é a que estava na tela.
  - Os identificadores e as posições das interfaces foram conferidos nos headers do SDK 10.0.22621.
- ✅ **Rajada de mensagens sem fila de banners.**
  - O Windows Phone mostra um banner por vez, devagar.
  - Agora a vigia faz um toast por remetente a cada despertar ("3 mensagens: …").
  - Cada conversa tem uma etiqueta (Tag/Group), e a central de ações guarda só o aviso mais novo de cada uma.
  - Outra mensagem do mesmo contato em menos de 10 s atualiza o aviso sem banner (SuppressPopup).
- ✅ **Tocar na foto do topo mostra os dados.** O texto do painel é selecionável, para copiar o endereço.
  - Pessoa: nome, endereço XMPP, status, se o OMEMO está ligado e o link `xmpp:`.
  - Sala: nome, endereço, assunto (vindo do Prose), quantas pessoas, o seu apelido, se está salva, se aceita OMEMO e o link para convidar (`xmpp:…?join`).
  - Tocar de novo fecha. Tocar no nome continua mostrando os participantes ou os aparelhos OMEMO.
- ✅ **Mesma mensagem repetida aparece todas as vezes.**
  - O filtro contra a mesma mensagem duas vezes (MAM depois da entrega normal) usava texto igual com até 5 s de diferença, e "oi" mandado várias vezes virava um só.
  - Agora vale a identificação da mensagem no Prose. O texto só conta como repetido se for exatamente no mesmo segundo e do mesmo autor.
- ✅ **Conversa abre na última mensagem.** A rolagem até o fim se repete nos tiques seguintes do timer, depois que o XAML mede os balões e as fotos. Antes ela parava no meio.
- ✅ **Menos lentidão.**
  - As três listas eram refeitas a cada mensagem e a cada aviso de sala, mesmo com a conversa aberta. Agora são marcadas para refazer e só são refeitas quando estão na tela, no máximo a cada tique (200 ms).
  - Ao abrir uma conversa, só as últimas 60 mensagens são desenhadas.
- ✅ **Notificação abre a conversa mesmo com "Minha conta" ou Configurações abertas.** O log mostrava `aberto pela notificação: …`, mas esses painéis ficavam por cima da conversa.
- ✅ **Tocar no bloco ou na notificação abre a conversa da mensagem.**
  - O toast leva `launch=` e o live tile leva `arguments=` (Windows 10 1607 ou mais novo) com o endereço do contato ou da sala.
  - O app lê o argumento no OnLaunched (bloco) e no OnActivated (toast do Windows 10, que antes caía num tratador vazio). Com o app fechado, o toque também monta a tela.
  - Vale para os avisos do app e da vigia. Fica no log como `aberto pela notificação: …`.
- ✅ **Listas e avisos sem endereço de arquivo.** A prévia da última mensagem nas listas, os toasts e o live tile mostravam o endereço do servidor quando a mensagem era uma foto ou um arquivo. Agora mostram "📷 Foto" ou "📎 nome do arquivo", com 🔒 quando o arquivo é cifrado. Também vale para os avisos de sala da vigia ("apelido: 📷 Foto").

---

## 2026-11-20 (tarde e fim da tarde)

Testado no Lumia: câmera, balão só com o nome, fotos cifradas nos dois sentidos com o Conversations e o Gajim.

### 2026-11-20 (fim da tarde): arquivos cifrados e OMEMO em salas (`c2acff9`)

- ✅ **Abrir fotos cifradas.** Fotos que chegam como `aesgcm://` (XEP-0454, enviadas pelo Conversations ou pelo Gajim com OMEMO) são baixadas e decifradas numa thread, com AES-256-GCM e IV de 12 ou 16 bytes. Ficam em `prose\Arquivos` e aparecem no balão com um cadeado. Outros tipos de arquivo cifrado ainda só mostram o nome.
- ✅ **Mandar cifrado.** Numa conversa com o cadeado ligado, a foto ou o arquivo é cifrado antes do upload, e a mensagem cifrada leva só o endereço `aesgcm://…#iv+chave`, sem o anexo OOB, que iria aberto.
- ✅ **HTTP próprio.** O download (GET) segue redirecionamentos e entende respostas em pedaços (chunked), com limite de 25 MB. Usa o mesmo rustls do upload.
- ✅ **OMEMO em salas fechadas** (testado em 2026-11-21 numa sala criada no Gajim: a conta convidada entra com o OMEMO ligado). As salas de membros sem anonimato (Group e PrivateChannel do Prose) ganham o cadeado, e o topo mostra "OMEMO". Salas públicas ou anônimas continuam sem cadeado, como no Conversations.

### 2026-11-20 (tarde): fotos pela câmera

- ✅ **Câmera na conversa.** Um botão ao lado do clipe abre a câmera do Windows (CameraCaptureUI). A foto é reduzida e enviada como anexo. Não exige permissão de câmera no manifesto. (`c07ec0c`)
- ✅ **Balão só com o nome do arquivo.** A foto aparece com o nome embaixo, e os outros arquivos com ícone e nome. Tocar abre o arquivo no navegador ou no app do Windows. O endereço do servidor não aparece mais.
- ✅ **Limite de botões da tela** subiu de 32 para 64 tratadores de clique.

---

## 2026-11-20

### Adicionado

- ✅ **Mandar fotos e arquivos (XEP-0363).** (`f4875f9`)
  - O clipe abre o seletor do Windows, e a cópia vai para a pasta do app com o nome original.
  - O Prose pede ao servidor o lugar do arquivo, e o upload (PUT HTTPS) é feito com o mesmo rustls que já funciona no Lumia.
  - A mensagem leva o endereço no texto e o anexo (OOB/SIMS), como o Gajim e o Conversations esperam.
  - Fotos grandes viram JPEG de até 1600 px antes do envio.
  - Fotos recebidas aparecem dentro do balão.
- ✅ **"Digitando" (chat states)** nos dois sentidos. Em sala, o topo diz quem está digitando. (`a744c06`)
- ✅ **Aparelhos OMEMO do contato.** Tocar no nome mostra a impressão digital de cada aparelho, a confiança e se está ativo, junto com a deste aparelho.
- ✅ **Sala com senha.** A aba SALAS ganhou um campo de senha, e o erro "a sala pede senha" diz o que fazer.
- ✅ **Filtro todas / contatos / salas em CONVERSAS.** A escolha fica lembrada entre aberturas. (`a0af1c7`)
- ✅ **Anel de status em volta da foto.** (`0914609`, `a0af1c7`)
  - Verde, laranja ou vermelho para disponível, ausente ou ocupado.
  - Aparece no topo da conversa, em "Minha conta", na lista de contatos e nas conversas.
  - Offline fica sem anel e com a foto apagada.
- ✅ **Painel "Minha conta".** Abre pelo ícone ao lado do +, no modelo da tela de conta do Gajim. (`088f5e6`)
  - Foto (trocar pelo seletor; o Prose redimensiona e publica pela XEP-0084).
  - Nome e usuário, endereço XMPP e fuso horário.
  - Status: Disponível, Ausente ou Ocupado.
  - Editar o nome (vCard e apelido, XEP-0172).
  - Impressão digital OMEMO e botão de sair.
  - Lugar reservado para outras contas.
- ✅ **Configurações de segundo plano.** (`de1a9a6`)
  - "Conexão com o app fechado" (padrão: desligada). Ao sair da tela, o app desliga a conexão do Prose e só a vigia fica.
  - "Avisos das salas com o app fechado": todas, menções (padrão) ou nenhum.

### Corrigido

- ✅ **Status demorava ou não mudava para os outros.** (`0d4ec35`)
  - Causa: a vigia, que é a segunda conexão da conta, sempre se anunciava "disponível". O Gajim e o Conversations mostram o recurso mais disponível, então escondiam o "ausente" do app.
  - Correção: a vigia agora repete o status escolhido, na conta e nas salas, em até cerca de 1 minuto.
- ✅ **Vigia presa em erro de leitura.** Ela repetia `0x80090330` (falha do TLS) a cada minuto por 20 minutos sem receber nada. Agora qualquer erro de leitura faz reconectar.
- ✅ **Foto da conta sumia a cada atualização.** (`8fbd5e8`, `f438ccb`)
  - Primeira causa: o Prose guarda a própria foto só na memória e não a pede de novo ao abrir. Agora ela é baixada do servidor ao conectar e guardada em `prose\Conta`.
  - Causa real: o botão Salvar do nome usava o `set_profile` do Prose, que grava um vCard novo sem FOTO, e o Prosody (`mod_vcard_legacy`) apagava a foto da conta junto. Agora só o nome é trocado no vCard atual.
  - O log diz o que o servidor respondeu sobre a foto: `foto da conta no servidor: …` ou `o servidor diz que a conta não tem foto`.

### Análise de logs

- **Noite com o app aberto em segundo plano.** A conexão do Prose seguia viva junto com a vigia: duas conexões completas recebendo tudo das salas. Isso levou à opção "Conexão com o app fechado", desligada por padrão.
- **Reconexões da vigia:**
  - Cada login novo com 12 salas custa cerca de 270 KB (as presenças das salas).
  - As quedas aparecem como `parada 19 s`, isto é, a conexão já estava morta havia uns 19 s quando o Windows avisou. O padrão bate com um NAT que derruba conexões paradas.
  - O espaço em branco adaptativo se ajustou entre 60 s e 240 s.
  - Houve conexões estáveis de até 11 281 s (mais de 3 h).
- **Upload de foto:** uma tentativa falhou por tempo esgotado ao conectar no servidor de upload (`os error 10060`). A seguinte passou, então parece uma falha momentânea do servidor ou da rede.
- ✅ `BackgroundTaskBuilder.Register 0x80070718` no gatilho "app atualizado": a nova tentativa logo depois da instalação falha. Não causa dano, porque a abertura do app registra a tarefa de novo em seguida. (Explicado no log desde 2026-11-21: é o registro do app que está abrindo.)

---

## 2026-11-19

### Adicionado

- ✅ **Salas de grupo (MUC).** (`00b523f`)
  - Aba SALAS: entrar por endereço e procurar salas públicas de um servidor (disco#items).
  - Na conversa da sala: apelido colorido em cada balão, participantes ao tocar no nome e `/sair`.
  - Validado: entrar na sala, mandar mensagem e emoticon, e sair.
- ✅ **Salas salvas (XEP-0402).** É a mesma lista do Gajim e do Conversations. (`3c3dcef`)
  - As salas marcadas para entrar sozinhas entram no login.
  - Entrar numa sala a salva na lista.
  - `/sair` sai e mantém a sala salva; `/esquecer` tira da lista.
- ✅ **Avisos de sala com o app fechado.** A vigia entra nas salas sem histórico e avisa conforme `/avisos todas | menções | nenhum`.
- ✅ **Polimento.** (`16467b5`)
  - Balões com os valores do Layout e texto selecionável.
  - Lupa que filtra as listas.
  - Ícone de grupo nas salas.
- ✅ **Fotos dos contatos (XEP-0084).** (`6d55522`) Aparecem por cima das iniciais.
- ✅ **Fotos das salas** pelo vCard da sala (XEP-0486). (`4c0cb33`) O log confirma as fotos baixadas.
- ✅ **OMEMO nas conversas particulares.** (`dae03d6`)
  - O cadeado liga e desliga o OMEMO da conversa.
  - Balões cifrados têm um cadeado.
  - Opção "conversas novas já cifradas".
  - A impressão digital deste aparelho aparece em blocos de 8.
- **Vigia: o espaço em branco se ajusta à rede.** (`7d880d8`)
  - Começa em 3 min.
  - Se a conexão cai em menos de 20 min, o intervalo desce abaixo do tempo que ela ficou parada (mínimo 1 min).
  - Depois de 1 h estável, sobe 1 min (máximo 10 min).

### Corrigido

- ✅ **App abria e fechava sem log.** (`d7aed01`, `136ecd9`)
  - Causa: com a aba SALAS, o app passou de 16 tratadores de clique.
  - O erro do OnLaunched agora vai para o log, com o texto do `IRestrictedErrorInfo`.
  - O limite subiu para 32 botões e 8 listas.
- ✅ **Menção em sala não avisava.** (`7edd757`) O Prose entra nas salas com o nome de exibição. Agora também contam a primeira palavra do apelido e o usuário da conta (3 letras ou mais).
- ✅ **Fotos não apareciam.** (`367c01a`) O endereço `ms-appdata:///local/` precisava do `prose/`, porque os dados ficam em `LocalState\prose`.
- ✅ **Impressão digital OMEMO vazia.** A lista de aparelhos do Prose só traz quem tem sessão. A identidade deste aparelho agora vem do registro `omemo_local_device`.
- **Listas recarregando paradas.** Os avisos de sala causavam releitura e redesenho várias vezes por minuto. Agora há no máximo uma releitura a cada 3 s, e só o que mudou vai para a tela.

---

## 2026-11-18

### Vigia (mensagens com o app fechado)

- **Keepalive não fecha mais o socket.** (`951a5b4`)
  - Antes, cancelar a leitura sem dado (`IAsyncInfo.Cancel`) fechava o socket, e a vigia fazia login a cada minuto. Isso gastou 22% de bateria numa noite.
  - Agora a leitura desiste com `CancelIOAsync`, e o socket vai para o broker com keepalive de 15 min.
- **Não lidas por contato.** As não lidas da vigia são somadas às conversas ao voltar para a tela e só zeram ao abrir a conversa. Num despertar com dados, a vigia lê a rajada inteira. (`9b02d88`)
- **Análise de log:** o Lumia ignora o keepalive de 15 min e acorda a vigia a cada cerca de 60 s (`KeepAliveTimerExpired`). Nesses despertares a vigia não lê nada e só escreve no socket quando o intervalo vence. (`80d6622`, `ec1ab94`)

---

## 2026-11-17

### Socket broker e vigia: testes S1 a S3

- ✅ **S1: o socket broker funciona no Lumia**, até com o app fechado (5 de 5). (`b7379a3`, `14b1df5`)
- ✅ **S2: TLS em segundo plano.** (`09c4458` a `61df803`)
  - O TLS do Windows (`UpgradeToSslAsync`) sobrevive ao app fechado.
  - O rustls perde as chaves quando o processo é novo, então a vigia usa o TLS do Windows.
  - Achados no aparelho:
    - certificado "ainda não válido", porque o relógio do Lumia estava uns 40 min atrasado;
    - `TransferOwnership 0x80070490` depois de atualizar o app (a tarefa precisa ser registrada de novo);
    - despertar sem dados esgotava a leitura (`0x800005B4`) e derrubava a conexão;
    - despertares de keepalive também precisam ler o socket.
- ✅ **S3a: vigia XMPP sobre o StreamSocket.** (`67074fe`, `cb6c073`, `efce541`)
  - Faz login completo sem tokio nem rustls: STARTTLS do Windows, SCRAM, bind, carbons e CSI inativo.
  - Recebeu mensagens no xmpp.social.br com o app fechado.
  - As notificações apareceram na central de ações.
- ✅ **S3b: vigia robusta.** (`381e2ab`, `3d2c254`, `3e0e0b8`)
  - Remonta stanzas partidas entre despertares.
  - Ignora mensagens repetidas, "digitando", recibos e carbons enviados.
  - Troca o conteúdo OMEMO por "Nova mensagem criptografada".
  - Bateria em segundo plano: 0%.
  - Teste de 1 h: entrega e reconexão funcionaram.
- ✅ **S3c: a vigia dentro do RedstoneChat.** (`4e30954`)
- **Novas tentativas automáticas.** (`1dbf0b1`)
  - No teste longo, com a tela apagada, a reconexão falhou porque a rede ainda dormia, e nada mais acordava a vigia.
  - Agora há três gatilhos: a cada 15 min, internet de volta e app atualizado.
- **Sem notificação dupla.** (`f6711a4`, `a481720`)
  - Com o app na tela, quem avisa é o Prose; fora dela, a vigia, que usa os nomes da lista de contatos.
  - O contador do bloco zera quando o app volta para a tela.

---

## 2026-11-16

### O Prose no ARM32 e o nascimento do RedstoneChat

- **Prose compilado para `thumbv7a-uwp-windows-msvc`.** (`5768c5e`, `a3eb2c9`, `7cde14d`)
  - O `windows-sys` precisou de correção para ARM32.
  - O protoc foi necessário para a libsignal.
  - O tokio-xmpp foi usado sem aws-lc, com o rustls-rustcrypto como provedor.
  - O SQLite foi embutido com `SQLITE_OS_WINRT`.
- ✅ **tokio-check: 6 de 6.** O tokio funciona no sandbox do UWP. (`c6170ea`)
- ✅ **prose-login: 6 de 6.** O Prose roda no Windows 10 Mobile. (`17ce6d0`)
- ✅ **prose-chat:** conversa nos dois sentidos com o Gajim. A conversa continua depois de apagar a tela. Também funcionaram o histórico ao abrir (MAM), o painel de pedido de presença e as várias conversas. (`2007e6c` a `78f971e`)
- **RedstoneChat vira o app oficial.** O nome é uma homenagem ao Redstone do Windows 10 Mobile. (`b97d142`)
  - Tela de login própria. (`2127d9c`)
  - Listas e conversa no visual do Layout. (`992cb88`)
  - Configurações. (`4b8d92c`)
  - Live tile, contador e notificações, com ícones próprios. (`a33ece9`, `25c5a56`)
- **Pedidos de presença.** (`223abe9`, `5f66aba`, `9037d81`)
  - O Lumia deixou de aparecer offline para o contato.
  - Os pedidos são sempre aprovados à mão, como no Gajim.
  - Validado com o Gajim.
- **ROADMAP.md** com a fase 2 e ideias dos plugins do Gajim. (`5f66aba`, `d831838`)

---

## 2026-11-15

### Fase 0 e 1: Rust no Lumia

- **Ambiente de build UWP ARM32.** Rust nightly com `build-std` e Windows SDK 10.0.22621. (`e58ee68`)
- **Servidor de testes:** Prosody 13 num servidor Linux de casa via Portainer, com CA local de teste. (`105b477`)
- **xmpp-probe:** login XMPP completo com STARTTLS e SCRAM-SHA-1/256, testado com os vetores das RFCs. (`01a73fa`, `57fdfc5`)
- **Qual TLS roda no Lumia.** (`c961c27`)
  - Só o rustls com rustls-rustcrypto compila e linka.
  - Falham o ring, o aws-lc-rs e o native-tls.
  - Handshake TLS 1.3 em 29 ms.
- ✅ **Primeiro cliente XMPP em Rust no Lumia**, chamando a WinRT direto pela ABI, sem crates de bindings. Login, presenças e mensagens funcionaram (TLS 1.3 em 28 ms, SCRAM em 184 ms). (`d096016`, `aaceeff`, `92f3fa6`)
- ✅ **Tela XAML.** (`a494f4d` a `bc581ea`)
  - Área visível e teclado tratados.
  - Corrigida a tela escura no ARM32: um struct `Thickness` passado por valor chegava como lixo; agora vai como 4 doubles soltos.
  - Enviar não tira mais o foco da caixa.
- ✅ **xmpp-chat:** conversa de verdade no Lumia, com reconexão depois de desligar o Wi-Fi e login em servidores públicos (isacloud.im, xmpp.social.br). (`722cc18` a `6e5c25f`)
- **Licença MPL-2.0.** (`df22714`)
