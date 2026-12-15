# Tutorial do RedstoneChat

Como instalar e usar o RedstoneChat no Lumia. Para compilar o app no PC, veja o [README](../README.md).

O RedstoneChat é um cliente XMPP para Windows 10 Mobile. Ele conversa com quem usa Gajim, Conversations, Monal, isaCloud e outros apps XMPP, em qualquer servidor.

## Sumário

1. [Instalar no Lumia](#1-instalar-no-lumia)
2. [Entrar na conta](#2-entrar-na-conta)
3. [A tela principal](#3-a-tela-principal)
4. [Conversar](#4-conversar)
5. [Fotos, arquivos, voz, figurinhas e GIFs](#5-fotos-arquivos-voz-figurinhas-e-gifs)
6. [Segurar uma mensagem](#6-segurar-uma-mensagem)
7. [Dados da conversa](#7-dados-da-conversa)
8. [Salas](#8-salas)
9. [Convites e desconhecidos](#9-convites-e-desconhecidos)
10. [Criptografia OMEMO](#10-criptografia-omemo)
11. [Minha conta e várias contas](#11-minha-conta-e-várias-contas)
12. [Configurações](#12-configurações)
13. [Avisos com o app fechado](#13-avisos-com-o-app-fechado)
14. [Comandos](#14-comandos)
15. [Problemas comuns](#15-problemas-comuns)

## 1. Instalar no Lumia

Precisa de um Lumia com Windows 10 Mobile 1703 (build 15063) ou mais novo.

1. No Lumia, abra *Configurações > Atualização e segurança > Para desenvolvedores* e ligue:
   - **Modo de desenvolvedor**;
   - **Descoberta de dispositivo**;
   - **Portal de Dispositivos**.
2. No navegador do PC, abra o endereço que o Portal mostra (`https://<ip-do-lumia>`) e faça o pareamento.
3. Em *Apps manager > Install app*, escolha o pacote `.appx`, baixado das [releases](https://github.com/ednelsonsantos/ReChat/releases/latest) ou compilado por você.
   - **Só na primeira instalação:** acrescente como dependência o `Microsoft.VCLibs.arm.14.00.appx`. Ele vem com as ferramentas de UWP do Visual Studio, em `C:\Program Files (x86)\Microsoft SDKs\Windows Kits\10\ExtensionSDKs\Microsoft.VCLibs\14.0\Appx\Retail\arm`.
   - Nas atualizações, basta o pacote novo: ele instala por cima e mantém contas, conversas e chaves.
   - Erro `0x80073CFD` ("A Prerequisite for an install could not be satisfied"): o Windows do aparelho é mais antigo que o 1703. Veja a versão em *Configurações > Sistema > Sobre*.
   - Erro `0x80073CF3` ("dependency or conflict validation"): faltou o VCLibs (ARM, não x86) como dependência, ou há outra versão do RedstoneChat instalada; desinstale e tente de novo.
   - O pacote instala ("Success"), mas o app mostra a tela preta e fecha sem escrever nada no log, e o Device Portal responde `0x80040200` ("Unavailable") ao abrir: o Windows do aparelho ficou num estado ruim, em que só abrem as versões que ele já conhecia (visto em 14/12/2026, junto com o "reiniciar" sumido do menu). Não é o pacote. Reinicie o aparelho (ligar + volume para baixo por 10 s, se o menu não oferecer) e instale de novo por cima. Não desinstale: isso apaga contas, conversas e chaves OMEMO.

## 2. Entrar na conta

Na tela **Entrar no RedstoneChat**:

1. **Endereço XMPP:** a conta completa, por exemplo `voce@xmpp.social.br`.
2. **Senha.** Ela fica guardada no cofre do Windows deste aparelho.
3. Toque em **Conectar**.

O servidor é achado pelo DNS. Só se o seu provedor mandar, abra **Opções avançadas de servidor** e preencha o **Servidor (Host)** e a **Porta** (5222).

Se o login for recusado, a tela diz o motivo que o servidor deu. Só "senha incorreta" é senha errada; os outros motivos (conta desativada, tentativas demais) aparecem com o texto do servidor.

## 3. A tela principal

As listas ficam em guias:

| Guia | O que mostra |
| --- | --- |
| **CONVERSAS** | Conversas com mensagens, da mais recente para a mais antiga. Os filtros **todas**, **contatos** e **salas** ficam lembrados. |
| **CONTATOS** | Os seus contatos, com a bolinha de presença: disponíveis primeiro, depois por nome. |
| **SALAS** | As salas em que você está e as salvas. Também serve para entrar e procurar salas. |
| **CONVITES** | Só aparece quando há pedido de contato ou mensagem de desconhecido (ver a [seção 9](#9-convites-e-desconhecidos)). |

Na barra de baixo:

- **minha conta:** nome, foto, status e as contas deste aparelho;
- **procurar:** filtra as conversas, os contatos e as salas;
- **nova conversa:** digite o endereço da pessoa (`amigo@servidor.org`);
- **configurações**, em *Mais*.

O bloco do RedstoneChat na tela inicial mostra a última mensagem e o total de não lidas de todas as contas.

**Sair do app e voltar.** Se o servidor permite (XEP-0198, como o xmpp.social.br e o isacloud.im), sair da tela não desliga a conta: a sessão fica guardada no servidor e, na volta, o app a retoma em menos de 1 s, com o que chegou nesse meio-tempo, sem entrar de novo nas salas. Uma queda de rede com o app aberto também se resolve sozinha. Depois de muito tempo fora (no isaCloud, cerca de 1 h) o servidor descarta a sessão e o app entra do zero. Nesse caso, as mensagens que você mandou pouco antes da queda e que o servidor não confirmou são conferidas no arquivo dele e reenviadas só se não tiverem chegado. Fechar o app de vez (voltar e fechar no X) sempre faz entrar do zero na próxima vez.

## 4. Conversar

Toque numa conversa ou num contato. No topo ficam o voltar, a foto, o nome (com "digitando..." quando a pessoa escreve) e a lupa, que procura dentro da conversa. O botão voltar do Lumia também volta para a lista.

Na barra de baixo:

- **campo de texto:** escreva e toque em ➤;
- **cadeado:** liga ou desliga a criptografia OMEMO (verde é ligado);
- **clipe** (dentro do campo): abre o painel de anexos;
- **microfone:** aparece no lugar do ➤ quando o campo está vazio e grava uma mensagem de voz.

**Formatação**, como no Gajim e no Conversations:

| Você escreve | Aparece |
| --- | --- |
| `*negrito*` | **negrito** |
| `_itálico_` | *itálico* |
| `` `código` `` | `código` |
| linhas entre ` ``` ` | bloco de código |

Na sua mensagem, ✓ quer dizer que chegou ao aparelho da pessoa, e ✓✓ azul que ela leu.

**Sem rede.** Texto, mensagem de voz e anexo mandados sem conexão (modo avião, sem sinal, ou com a rede caindo) aparecem na conversa com um **relógio** no lugar do ✓ e o aviso "sem conexão: … vai quando a conexão voltar". Quando a conexão volta, eles saem sozinhos, na ordem, e o relógio dá lugar ao balão normal. A fila fica guardada na pasta da conta, então vale mesmo se o app for fechado ou o celular reiniciar no meio. Para desistir de uma, segure o balão com relógio e toque em … > **Retirar**: ela só sai da fila. Correção e reação feitas sem rede também esperam: o balão já mostra o texto corrigido ou o emoji, com o relógio, e tocar de novo no mesmo emoji desfaz. Figurinha também espera, já com a imagem no balão. O GIF precisa de rede para a busca, mas se a conexão cair depois de escolhido, ele vai para a fila. A reação a uma mensagem que ainda não saiu espera ela sair.

Se a rede cair logo depois de você mandar, antes de o servidor confirmar, a mensagem também fica guardada em arquivo: na próxima vez que o app entrar, ela é conferida e reenviada se não tiver chegado, mesmo que o Windows tenha fechado o app nesse meio-tempo.

Links no texto são tocáveis e, com a prévia ligada nas Configurações, mostram título e foto da página.

Emojis muito novos, que o Windows 10 Mobile não desenha, aparecem como um parecido (🥰 vira 😍). Quem recebe vê o original.

## 5. Fotos, arquivos, voz, figurinhas e GIFs

O clipe abre um painel em grade:

| Botão | O que faz |
| --- | --- |
| **Foto ou arquivo** | Escolhe uma foto ou um documento do aparelho. |
| **Câmera** | Tira a foto na hora. |
| **Figurinhas** | A sua biblioteca. Toque para enviar; ☆ marca como favorita; a lixeira apaga. |
| **GIF** | Busca no GIPHY e no KLIPY (o pacote público não tem esta opção). Com **Figurinha** ligado, o GIF vai como figurinha e fica salvo nela. |
| **Figurinha de foto** | Transforma uma foto sua numa figurinha. |

Com a criptografia ligada, as fotos e os arquivos vão cifrados (como no Conversations).

**Mensagem de voz:** toque no microfone para gravar (até 5 minutos), ➤ para enviar e **Cancelar** para descartar. O Windows pede a permissão do microfone uma vez. A mensagem vai em M4A, que o Gajim e o Conversations tocam.

## 6. Segurar uma mensagem

Segure um balão para abrir o menu. Na linha de cima ficam:

- **reações:** os emojis; o botão ao lado deles mostra mais emojis;
- **responder** (seta): a mensagem citada aparece acima da sua;
- **mais** (…): abre as outras opções.

As outras opções:

- **Encaminhar:** manda para outra conversa;
- **Editar:** corrige uma mensagem sua;
- **Copiar**;
- **Salvar figurinha:** guarda uma figurinha recebida na sua biblioteca;
- **Retirar (apagar para todos):** só nas suas. Também some no Gajim e no Conversations.

## 7. Dados da conversa

Toque no nome ou na foto no topo da conversa:

- **contato:** endereço (dá para selecionar e copiar) e os aparelhos OMEMO dele, com a impressão digital de cada um;
- **sala:** nome, endereço, assunto, quantas pessoas, o seu apelido, se aceita OMEMO e o link para convidar.

Os botões pedem um segundo toque para confirmar:

| Botão | O que faz |
| --- | --- |
| **Remover contato** | Tira a pessoa da sua lista. Para quem não é contato, o botão é **Fechar esta conversa**. |
| **Bloquear** / **Desbloquear** | Bloqueia no servidor: a pessoa não manda mais nada nem vê quando você está online. Vale também nos seus outros apps. |
| **Silenciar avisos desta conversa** | Para de avisar dessa conversa; o mesmo botão volta a avisar. |
| **Sair da sala** / **Sair e esquecer a sala** | Nas salas: sair (continua salva) ou sair e tirar da lista. |
| **Avisos desta sala** | Nas salas: cada toque troca entre só menções, todas e nenhum. |

## 8. Salas

Na guia **SALAS**:

- **Entrar:** digite o endereço (`sala@conference.servidor.org`) e toque em **Entrar**. Se a sala pedir, preencha a senha.
- **Procurar:** digite um servidor (vazio procura no seu) e toque em **Procurar**. Toque numa sala do resultado para entrar.

As salas salvas são as mesmas do Gajim e do Conversations. Nas salas, o seu apelido é o **Nome** de *Minha conta*. Quando alguém cita o seu apelido, a mensagem avisa mesmo com os avisos da sala em "só menções".

Salas fechadas (só membros e sem anonimato) aceitam OMEMO e mostram o cadeado. Salas públicas ficam sem cifra, como no Conversations.

## 9. Convites e desconhecidos

A guia **CONVITES** aparece quando há alguma destas coisas:

- **Pedido de contato:** **Aceitar** deixa a pessoa ver quando você está online e pede para ver o dela; **Recusar** nega.
- **Mensagem de quem não está nos seus contatos:** a conversa fica aqui, sem aviso e sem contar como não lida. **Aceitar** leva a conversa para CONVERSAS; **Recusar** bloqueia quem mandou.

Toque no item e depois no botão. Se você responder a um desconhecido, a conversa também passa a valer como aceita.

## 10. Criptografia OMEMO

O OMEMO cifra as mensagens de ponta a ponta: nem o servidor lê. É o mesmo do Gajim, do Conversations e do Monal.

- **Ligado por padrão** em toda conversa particular com quem usa OMEMO.
- **O cadeado segue a conversa:** se a última mensagem veio cifrada (do contato ou de outro aparelho seu), o cadeado liga; se veio sem cifra, desliga. Assim, ligar ou desligar no Gajim vale aqui depois da próxima mensagem. Tocar no cadeado vale até a próxima mensagem de outro aparelho.
- **Impressão digital deste aparelho:** fica em *Configurações > Criptografia OMEMO*. Compare com a que aparece no app da outra pessoa para confiar neste aparelho.

**Mensagem que não abriu.** Aparece `🔒 Mensagem cifrada que não abriu neste aparelho` quando o app de quem mandou ainda não conhecia o Lumia e cifrou só para os outros aparelhos. Isso costuma acontecer numa conversa nova ou depois de trocar de aparelho.

- Essa mensagem não tem como abrir aqui. Peça para a pessoa reenviar.
- Responder pelo Lumia também resolve: o envio cria a sessão com os aparelhos da pessoa.

## 11. Minha conta e várias contas

Em **minha conta**:

- **Nome:** aparece para os contatos e é o seu apelido nas salas. Ao salvar, o app entra de novo nas salas com o nome novo.
- **Trocar foto.**
- **Status:** Disponível, Ausente ou Ocupado.
- **Mensagem de status:** aparece embaixo do seu nome no Gajim e no Conversations. Vazio apaga.
- **Contas neste aparelho:** até 2 contas.
  - **+ Adicionar outra conta** abre o login, com **Voltar para a conta de antes**.
  - Toque numa conta da lista para pô-la na tela.
  - **Sair desta conta** tira só a conta da tela e passa para a próxima.

Uma conta fica na tela por vez, e as outras continuam avisando de mensagens novas.

Várias contas só aparecem em aparelhos com 1 GB de memória ou mais (como o Lumia 640 XL). Nos de 512 MB, a seção **Contas neste aparelho** não aparece, e só a conta na tela recebe avisos. O aviso diz de qual conta é ("Fulano → conta"), e tocar nele abre a conta e a conversa certas.

## 12. Configurações

| Seção | O que tem |
| --- | --- |
| **Conta** | Com quem você está conectado e por qual servidor; **Sair da conta**. |
| **Tema escuro OLED puro** | Fundo totalmente preto, que economiza bateria. |
| **Notificações e Live Tile** | Avisos e bloco com não lidas; mostra como está a vigia. |
| **Criptografia OMEMO** | Liga ou desliga o padrão; impressão digital deste aparelho. |
| **Conversas** | **Avisar quando eu ler** (✓✓ azul para quem mandou) e **Prévia de links**. |
| **Conexão com o app fechado** | Desligado (recomendado): ao sair da tela, só a vigia fica ligada. Ligado: o app continua conectado e gasta mais bateria. |
| **Avisos das salas com o app fechado** | Padrão das salas (só menções, todas ou nenhum), **Desligar em todas** e **Ligar em todas**, e a lista de cada sala: toque para trocar. |
| **Bloqueados** | Lista de quem você bloqueou. |
| **Sobre o RedstoneChat** | Versão instalada, novidades dela e **Ver o changelog**, que abre dentro do app. |

## 13. Avisos com o app fechado

Com as notificações ligadas, uma segunda conexão, a **vigia** (`RedstoneChat-vigia`), fica com o Windows. Ela acorda o app quando chega mensagem, mostra o aviso e atualiza o bloco.

- Uma rajada de mensagens vira um aviso só ("3 mensagens: …").
- Tocar no aviso ou no bloco abre a conversa.
- Mensagens de desconhecidos não avisam: ficam em CONVITES.
- Em salas grandes, escolher **Nenhum** nos avisos economiza bateria e dados, porque a vigia nem entra nelas.
- O Windows fecha a conexão da vigia de tempos em tempos (a cada 7 a 25 minutos), e ela volta sozinha. Se o servidor permite (XEP-0198, como o xmpp.social.br e o isacloud.im), ela **retoma a sessão**: não entra de novo nas salas, e a volta gasta poucos KB em vez de uns 220 KB.
- Mensagens que chegaram com o celular sem rede (modo avião, sem sinal) avisam quando a rede volta, uma vez cada. O servidor anuncia guardar a sessão por até 24 h (na prática, o isaCloud guardou cerca de 1 h); nesse tempo a conta pode aparecer online para os contatos.

O Windows pode pedir para permitir o RedstoneChat em segundo plano. Deixe sempre permitido.

## 14. Comandos

Digitados no campo de texto de uma conversa:

| Comando | O que faz |
| --- | --- |
| `/pedir` | Pede para ver o status do contato. |
| `/aceitar` | Aceita todos os pedidos de contato pendentes. |
| `/conta` | Sai da conta e volta para o login. |
| `/sair` | Numa sala: sai, e ela continua salva. |
| `/esquecer` | Numa sala: sai e tira da lista. |
| `/avisos todas`, `/avisos menções`, `/avisos nenhum` | Numa sala: os avisos dela. O mesmo que o botão nos dados da sala. |

## 15. Problemas comuns

| Problema | O que fazer |
| --- | --- |
| Horário das mensagens 1 h adiantado | O fuso do Lumia ainda usa o horário de verão antigo do Brasil. Escolha o fuso "(UTC-03:00) Salvador" ou "Cayenne, Fortaleza" e acerte a hora à mão (a hora automática só atualiza pelo chip). |
| `🔒 Mensagem cifrada que não abriu` | Ver a [seção 10](#10-criptografia-omemo). |
| Login recusado com a senha certa | Confira o endereço completo. Se você preencheu o servidor manual de outra conta, apague: o DNS acha o certo. |
| Não chegam avisos com o app fechado | Confira se as notificações estão ligadas nas Configurações e se o RedstoneChat está permitido em segundo plano no Windows. |
| Emoji aparece como quadrado | É um emoji mais novo que a fonte do Windows 10 Mobile. Os mais usados já são trocados; avise qual foi para entrar na lista. |

**Log para diagnóstico:** o app grava `redstone-chat.log` na pasta temporária dele (`AC\Temp`). No Portal de Dispositivos, abra *File explorer > LocalAppData > XMPPRUST.REDSTONECHAT… > AC > Temp*. O log não guarda senhas nem o texto das mensagens, mas traz o seu endereço, os dos contatos, as salas e a impressão digital do OMEMO: não publique o arquivo inteiro.
