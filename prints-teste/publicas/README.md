# Testes do RedstoneChat no Lumia

Lumia 640 XL · Windows 10 Mobile 1703 (build 15063)

Todos os prints tirados no aparelho durante os testes do Xmpp-Rust, em ordem. Contas, contatos e o endereço da rede de casa foram trocados por dados fictícios (as tarjas amarelas); avatares e rostos ficam cobertos.

**58 prints · 8 fases · 43 com dados trocados · 15 a 22 de novembro de 2026**

Toque num print para abrir em tamanho real. O que mudou em cada data está no [CHANGELOG](../../CHANGELOG.md), e o uso do app no [tutorial](../../docs/tutorial.md).

## 15 nov · Rust e XAML no Lumia (Prosody de casa)

O primeiro app em Rust puro com tela XAML, login no Prosody de casa e os erros explicados para quem usa.

| <a href="01-login-recusado.png"><img src="01-login-recusado.png" alt="Login recusado" width="220"></a><br><b>Login recusado</b><br>A recusa do SCRAM aparece explicada para quem usa.<br><sub>✅ validado</sub> | <a href="p02-starttls-ok.png"><img src="p02-starttls-ok.png" alt="STARTTLS ok" width="220"></a><br><b>STARTTLS ok</b><br>TLS 1.3, cifra, certificado e tempos do primeiro login.<br><sub>✅ validado · dados trocados</sub> | <a href="02-login-recusado-cofre.png"><img src="02-login-recusado-cofre.png" alt="Senha fora do cofre" width="220"></a><br><b>Senha fora do cofre</b><br>Senha errada apaga a conta salva no cofre do Windows.<br><sub>✅ validado</sub> |
| --- | --- | --- |
| <a href="03-login-dica-maiuscula.png"><img src="03-login-dica-maiuscula.png" alt="Dica da maiúscula" width="220"></a><br><b>Dica da maiúscula</b><br>Mostra o usuário usado e lembra do teclado.<br><sub>✅ validado</sub> | <a href="p05-login-completo.png"><img src="p05-login-completo.png" alt="Login completo" width="220"></a><br><b>Login completo</b><br>Sessão inteira: TLS, SASL, Stream Management, ping, mensagens.<br><sub>✅ validado · dados trocados</sub> | <a href="04-primeira-tela-xaml.png"><img src="04-primeira-tela-xaml.png" alt="Primeira tela" width="220"></a><br><b>Primeira tela</b><br>Rust + XAML com medidas da janela.<br><sub>✅ validado</sub> |
| <a href="05-primeira-conversa.png"><img src="05-primeira-conversa.png" alt="Primeiras mensagens" width="220"></a><br><b>Primeiras mensagens</b><br>Campo de texto e Enviar funcionando.<br><sub>✅ validado</sub> | <a href="p08-conversa-e-quedas-de-rede.png"><img src="p08-conversa-e-quedas-de-rede.png" alt="Conversa e quedas de rede" width="220"></a><br><b>Conversa e quedas de rede</b><br>Mensagens de outro usuário de teste e as quedas explicadas.<br><sub>✅ validado · dados trocados</sub> | <a href="06-erros-de-conexao.png"><img src="06-erros-de-conexao.png" alt="Erros de conexão" width="220"></a><br><b>Erros de conexão</b><br>Servidor inexistente e senha errada, um por linha.<br><sub>✅ validado</sub> |

## 15 nov · Primeiro servidor público

O mesmo app entrando num servidor XMPP público de verdade e conversando com o Gajim no PC.

| <a href="p10-mensagem-de-boas-vindas.png"><img src="p10-mensagem-de-boas-vindas.png" alt="Mensagem de boas-vindas" width="220"></a><br><b>Mensagem de boas-vindas</b><br>Primeiro login num servidor público real.<br><sub>✅ validado · dados trocados</sub> | <a href="p11-do-outro-lado-pc.png"><img src="p11-do-outro-lado-pc.png" alt="Do outro lado (PC)" width="220"></a><br><b>Do outro lado (PC)</b><br>A conversa vista no cliente do computador.<br><sub>✅ validado · dados trocados</sub> | <a href="p12-online-no-servidor-publico.png"><img src="p12-online-no-servidor-publico.png" alt="Online no servidor público" width="220"></a><br><b>Online no servidor público</b><br>TLS 1.3 e pedido de presença.<br><sub>✅ validado · dados trocados</sub> |
| --- | --- | --- |
| <a href="p13-presenca-aceita.png"><img src="p13-presenca-aceita.png" alt="Presença aceita" width="220"></a><br><b>Presença aceita</b><br>Pedido e aceite de presença dos dois lados.<br><sub>✅ validado · dados trocados</sub> | <a href="p14-perfil-no-pc.png"><img src="p14-perfil-no-pc.png" alt="Perfil no PC" width="220"></a><br><b>Perfil no PC</b><br>O contato aparece disponível no computador.<br><sub>✅ validado · dados trocados</sub> | <a href="p15-quedas-no-publico.png"><img src="p15-quedas-no-publico.png" alt="Quedas no público" width="220"></a><br><b>Quedas no público</b><br>Reconexão depois de “forcibly closed”.<br><sub>✅ validado · dados trocados</sub> |

## 16 nov · O Prose no ARM32

O tokio rodou no aparelho e o motor Prose, com banco SQLite e OMEMO, passou a cuidar da conexão.

| <a href="07-tokio-no-lumia.png"><img src="07-tokio-no-lumia.png" alt="tokio no Lumia" width="220"></a><br><b>tokio no Lumia</b><br>6 de 6 testes: timer, DNS, TCP e multi_thread.<br><sub>✅ validado</sub> | <a href="p17-prose-no-lumia.png"><img src="p17-prose-no-lumia.png" alt="Prose no Lumia" width="220"></a><br><b>Prose no Lumia</b><br>TLS, banco SQLite, OMEMO, login e contatos pelo Prose.<br><sub>✅ validado · dados trocados</sub> | <a href="p18-conversa-via-prose.png"><img src="p18-conversa-via-prose.png" alt="Conversa via Prose" width="220"></a><br><b>Conversa via Prose</b><br>Mensagens recebidas pelo motor Prose.<br><sub>✅ validado · dados trocados</sub> |
| --- | --- | --- |
| <a href="p19-do-outro-lado.png"><img src="p19-do-outro-lado.png" alt="Do outro lado" width="220"></a><br><b>Do outro lado</b><br>As mesmas mensagens no cliente do PC.<br><sub>✅ validado · dados trocados</sub> | <a href="p20-historico-mam.png"><img src="p20-historico-mam.png" alt="Histórico (MAM)" width="220"></a><br><b>Histórico (MAM)</b><br>Conversa anterior carregada do servidor.<br><sub>✅ validado · dados trocados</sub> | <a href="p21-presenca-pelo-prose.png"><img src="p21-presenca-pelo-prose.png" alt="Presença pelo Prose" width="220"></a><br><b>Presença pelo Prose</b><br>Pedidos de presença tratados pelo app.<br><sub>✅ validado · dados trocados</sub> |

## 16 nov · Nasce o RedstoneChat

O app ganhou nome, tela de entrada, listas no estilo do Windows Phone, bloco ao vivo e notificações.

| <a href="p22-entrar-no-redstonechat.png"><img src="p22-entrar-no-redstonechat.png" alt="Entrar no RedstoneChat" width="220"></a><br><b>Entrar no RedstoneChat</b><br>Tela de login com senha no cofre do Windows.<br><sub>✅ validado · dados trocados</sub> | <a href="p23-conversas.png"><img src="p23-conversas.png" alt="Conversas" width="220"></a><br><b>Conversas</b><br>Lista com prévia e “mensagem cifrada”.<br><sub>✅ validado · dados trocados</sub> | <a href="p24-contatos.png"><img src="p24-contatos.png" alt="Contatos" width="220"></a><br><b>Contatos</b><br>Lista de contatos com status.<br><sub>✅ validado · dados trocados</sub> |
| --- | --- | --- |
| <a href="08-redstonechat-primeira-tela.png"><img src="08-redstonechat-primeira-tela.png" alt="Salas (vazio)" width="220"></a><br><b>Salas (vazio)</b><br>Aba Salas da primeira versão.<br><sub>✅ validado</sub> | <a href="p26-configuracoes.png"><img src="p26-configuracoes.png" alt="Configurações" width="220"></a><br><b>Configurações</b><br>Tema OLED, notificações e OMEMO.<br><sub>✅ validado · dados trocados</sub> | <a href="p27-bloco-ao-vivo.png"><img src="p27-bloco-ao-vivo.png" alt="Bloco ao vivo" width="220"></a><br><b>Bloco ao vivo</b><br>Última mensagem no bloco da tela inicial.<br><sub>✅ validado · dados trocados</sub> |
| <a href="p28-notificacao.png"><img src="p28-notificacao.png" alt="Notificação" width="220"></a><br><b>Notificação</b><br>Aviso do RedstoneChat na central.<br><sub>✅ validado · dados trocados</sub> |  |  |

## 17–18 nov · Mensagens com o app fechado

O Broker Check provou que o Windows entrega o socket para a tarefa de fundo; depois veio a vigia do RedstoneChat.

| <a href="p29-broker-check-s1.png"><img src="p29-broker-check-s1.png" alt="Broker Check S1" width="220"></a><br><b>Broker Check S1</b><br>Primeira tarefa de fundo registrada.<br><sub>✅ validado · dados trocados</sub> | <a href="p30-broker-check-s1-erro.png"><img src="p30-broker-check-s1-erro.png" alt="Broker Check S1 (erro)" width="220"></a><br><b>Broker Check S1 (erro)</b><br>ConnectAsync falhando e o log explicando.<br><sub>✅ validado · dados trocados</sub> | <a href="p31-s1-s2-tls.png"><img src="p31-s1-s2-tls.png" alt="S1 + S2: TLS" width="220"></a><br><b>S1 + S2: TLS</b><br>TCP, rustls e TLS do Windows no socket entregue.<br><sub>✅ validado · dados trocados</sub> |
| --- | --- | --- |
| <a href="p32-s2-transferownership.png"><img src="p32-s2-transferownership.png" alt="S2: TransferOwnership" width="220"></a><br><b>S2: TransferOwnership</b><br>O erro 0x80070490 do TransferOwnership.<br><sub>✅ validado · dados trocados</sub> | <a href="09-notificacoes-segundo-plano.png"><img src="09-notificacoes-segundo-plano.png" alt="Avisos do Broker Check" width="220"></a><br><b>Avisos do Broker Check</b><br>Mensagens do PC chegando nos dois TLS.<br><sub>✅ validado</sub> | <a href="10-central-de-notificacoes.png"><img src="10-central-de-notificacoes.png" alt="Central de notificações" width="220"></a><br><b>Central de notificações</b><br>Avisos agrupados.<br><sub>✅ validado</sub> |
| <a href="p35-keepalive-do-windows.png"><img src="p35-keepalive-do-windows.png" alt="Keepalive do Windows" width="220"></a><br><b>Keepalive do Windows</b><br>Socket devolvido e acordado várias vezes.<br><sub>✅ validado · dados trocados</sub> | <a href="p36-s3-vigia-xmpp.png"><img src="p36-s3-vigia-xmpp.png" alt="S3: vigia XMPP" width="220"></a><br><b>S3: vigia XMPP</b><br>A vigia recebendo mensagens com o app fechado.<br><sub>✅ validado · dados trocados</sub> | <a href="p37-mensagens-com-o-app-fechado.png"><img src="p37-mensagens-com-o-app-fechado.png" alt="Mensagens com o app fechado" width="220"></a><br><b>Mensagens com o app fechado</b><br>Vários avisos chegando pela vigia.<br><sub>✅ validado · dados trocados</sub> |
| <a href="p38-aviso-de-mensagem-cifrada.png"><img src="p38-aviso-de-mensagem-cifrada.png" alt="Aviso de mensagem cifrada" width="220"></a><br><b>Aviso de mensagem cifrada</b><br>OMEMO avisado com o app fechado.<br><sub>✅ validado · dados trocados</sub> | <a href="p39-mais-avisos.png"><img src="p39-mais-avisos.png" alt="Mais avisos" width="220"></a><br><b>Mais avisos</b><br>Sequência de mensagens pela vigia.<br><sub>✅ validado · dados trocados</sub> | <a href="p40-vigia-completa.png"><img src="p40-vigia-completa.png" alt="Vigia completa" width="220"></a><br><b>Vigia completa</b><br>TLS, SCRAM, bind, CSI e carbons na vigia.<br><sub>✅ validado · dados trocados</sub> |
| <a href="11-segundo-plano-permitido.png"><img src="11-segundo-plano-permitido.png" alt="Segundo plano liberado" width="220"></a><br><b>Segundo plano liberado</b><br>“Sempre permitido” para o Broker Check.<br><sub>✅ validado</sub> | <a href="p42-vigia-desconectada.png"><img src="p42-vigia-desconectada.png" alt="Vigia desconectada" width="220"></a><br><b>Vigia desconectada</b><br>Aviso quando a vigia não consegue voltar.<br><sub>✅ validado · dados trocados</sub> | <a href="p43-vigia-e-quedas.png"><img src="p43-vigia-e-quedas.png" alt="Vigia e quedas" width="220"></a><br><b>Vigia e quedas</b><br>Keepalive e reconexão no log.<br><sub>✅ validado · dados trocados</sub> |
| <a href="12-segundo-plano-broker.png"><img src="12-segundo-plano-broker.png" alt="Consumo do teste" width="220"></a><br><b>Consumo do teste</b><br>4% com a tela de fundo.<br><sub>✅ validado</sub> | <a href="p45-avisos-do-redstonechat.png"><img src="p45-avisos-do-redstonechat.png" alt="Avisos do RedstoneChat" width="220"></a><br><b>Avisos do RedstoneChat</b><br>Notificações já com o app de verdade.<br><sub>✅ validado · dados trocados</sub> | <a href="13-segundo-plano-redstonechat.png"><img src="13-segundo-plano-redstonechat.png" alt="RedstoneChat em segundo plano" width="220"></a><br><b>RedstoneChat em segundo plano</b><br>“Sempre permitido”.<br><sub>✅ validado</sub> |

## 19–20 nov · OMEMO, fotos e figurinhas

Mensagens cifradas entre clientes diferentes, fotos com cadeado e a tela de figurinhas.

| <a href="p47-lista-com-omemo.png"><img src="p47-lista-com-omemo.png" alt="Lista com OMEMO" width="220"></a><br><b>Lista com OMEMO</b><br>Prévia de mensagem cifrada e contador.<br><sub>✅ validado · dados trocados</sub> | <a href="p48-omemo-de-outro-cliente.png"><img src="p48-omemo-de-outro-cliente.png" alt="OMEMO de outro cliente" width="220"></a><br><b>OMEMO de outro cliente</b><br>Mensagem que só o texto reserva chegou.<br><sub>✅ validado · dados trocados</sub> | <a href="14-segundo-plano-uso.png"><img src="14-segundo-plano-uso.png" alt="Consumo do RedstoneChat" width="220"></a><br><b>Consumo do RedstoneChat</b><br>8% em uso, 65% com a tela de fundo.<br><sub>✅ validado</sub> |
| --- | --- | --- |
| <a href="p50-perfil-no-gajim.png"><img src="p50-perfil-no-gajim.png" alt="Perfil no Gajim" width="220"></a><br><b>Perfil no Gajim</b><br>Conta e status vistos do Gajim.<br><sub>✅ validado · dados trocados</sub> | <a href="p51-fotos-e-cadeados.png"><img src="p51-fotos-e-cadeados.png" alt="Fotos e cadeados" width="220"></a><br><b>Fotos e cadeados</b><br>Fotos cifradas e o cadeado em cada balão.<br><sub>✅ validado · dados trocados</sub> | <a href="p52-aparelhos-omemo.png"><img src="p52-aparelhos-omemo.png" alt="Aparelhos OMEMO" width="220"></a><br><b>Aparelhos OMEMO</b><br>Contato sem OMEMO e a impressão digital deste aparelho.<br><sub>✅ validado · dados trocados</sub> |
| <a href="p53-tela-de-figurinhas.png"><img src="p53-tela-de-figurinhas.png" alt="Tela de figurinhas" width="220"></a><br><b>Tela de figurinhas</b><br>Biblioteca vazia com a dica de salvar.<br><sub>✅ validado · dados trocados</sub> |  |  |

## 21 nov · Voz e barra nova

Figurinha de foto, mensagem de voz em M4A e a barra de digitar redesenhada a partir do isaCloud.

| <a href="15-figurinha-enviada.png"><img src="15-figurinha-enviada.png" alt="Figurinha de foto" width="220"></a><br><b>Figurinha de foto</b><br>Enviada e lida (✓✓ azul) com a barra antiga.<br><sub>✅ validado · dados trocados</sub> | <a href="16-isacloud-figurinha.png"><img src="16-isacloud-figurinha.png" alt="No isaCloud Android" width="220"></a><br><b>No isaCloud Android</b><br>A figurinha chegando do outro lado.<br><sub>referência · dados trocados</sub> | <a href="17-isacloud-menu-anexos.png"><img src="17-isacloud-menu-anexos.png" alt="O modelo da barra" width="220"></a><br><b>O modelo da barra</b><br>Menu de anexos do isaCloud.<br><sub>referência · dados trocados</sub> |
| --- | --- | --- |
| <a href="18-voz-e-barra-nova.png"><img src="18-voz-e-barra-nova.png" alt="Voz e barra nova" width="220"></a><br><b>Voz e barra nova</b><br>Voz com e sem OMEMO, ✓✓ azul, clipe no campo.<br><sub>✅ validado</sub> |  |  |

## 21–22 nov · Várias contas e os testes finais

Até 2 contas no aparelho, cada uma com a sua vigia, e a rodada de testes atrás de bugs. O print mostra dois problemas que esta rodada achou e corrigiu.

| <a href="19-omemo-que-nao-abriu.png"><img src="19-omemo-que-nao-abriu.png" alt="OMEMO que não abriu" width="220"></a><br><b>OMEMO que não abriu</b><br>Aviso repetido em cada mensagem e a conversa sem o campo de digitar.<br><sub>corrigido no 1208, em teste · dados trocados</sub> |  |  |
| --- | --- | --- |

Sem print ainda:

- **Várias contas:** troca em Minha conta; o aviso diz de qual conta é e abre a conta certa; o bloco soma todas. Validado em 22/11.
- **Conexão com a tela bloqueada:** espera crescente até 10 min entre tentativas; uma noite inteira sem gastar bateria à toa. Validado no log de 22/11.
- **Mensagem de status** e **nome novo nas salas** na hora. Validados em 22/11.
- **Formatação** (*negrito*, _itálico_, `código`), **bloquear contato** e **mensagens de desconhecidos** seguradas na guia CONVITES. Em teste.
- **Emojis novos** (🥰 e outros) trocados por um parecido que o Lumia desenha, em vez de dois quadrados. Em teste.
- **Cadeado que segue a conversa:** mensagem cifrada liga o OMEMO, sem cifra desliga. Em teste.

---

Xmpp-Rust · RedstoneChat. Servidores de teste: Prosody próprio nas primeiras fases, depois xmpp.social.br e isacloud.im. Do outro lado: Gajim, Conversations, Monal e isaCloud. Como usar o app: [docs/tutorial.md](../../docs/tutorial.md) no repositório.
