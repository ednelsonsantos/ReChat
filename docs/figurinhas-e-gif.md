# Figurinhas e GIF no RedstoneChat: análise e plano

Escrita em 20/11/2026, a partir dos guias do isaCloud (iOS e Android), onde as duas coisas já
existem e funcionam. Os guias ficam na pasta `gifs e figurinhas/`, que é material de referência
e não vai para o git.

O objetivo é o RedstoneChat **falar o mesmo protocolo** dos outros dois apps, para figurinhas e
GIFs irem e virem entre o Lumia, o iPhone e o Android. As telas são adaptadas ao Windows 10 Mobile.

## 1. O que precisa ser igual aos outros apps

**Figurinha (XEP-0449, versão mínima que o iOS e o Android usam):**

```xml
<message type='chat' to='…'>
  <body>https://upload…/abc.png</body>
  <x xmlns='jabber:x:oob'><url>https://upload…/abc.png</url></x>
  <sticker xmlns='urn:xmpp:stickers:0'/>
</message>
```

- É uma mensagem de arquivo comum (HTTP Upload + OOB) com o marcador vazio `<sticker/>`.
- **Com OMEMO:** o link `aesgcm://…` vai cifrado e o `<sticker/>` vai **fora** da criptografia.
- **Reconhecimento:** pelo elemento, nunca pelo nome do arquivo.
- **Formato:** PNG 512×512 com transparência, ou GIF animado de tamanho livre.
- **Tipo do arquivo:** é lido pelos bytes. `GIF8` é GIF, e `89 50 4E 47` é PNG. Com OMEMO o nome
  do arquivo pode vir sem extensão.
- **O arquivo sobe como está:** sem recomprimir. Um PNG que vira JPEG perde a transparência, e um
  GIF perde a animação.
- O Android também manda SFS (`<file-sharing/>` com `<dimensions>` e hash) em texto claro, e
  aceita figurinha só com SFS, sem OOB. Para nós, **receber** SFS é desejável e **enviar** não é
  necessário: o iOS manda só OOB.
- Quem não conhece a XEP vê uma imagem comum. Nada quebra.

**GIF comum:** um arquivo `.gif` enviado como qualquer imagem. Não há protocolo novo; o que existe é
só o seletor (GIPHY e KLIPY).

**Figurinha a partir de GIF:** uma figurinha comum com `image/gif`, na menor versão animada do
provedor (`fixed_width_small` no GIPHY, `xs`/`sm` no KLIPY), nunca `_still`, `mp4` ou `webp`.

## 2. O que o RedstoneChat já tem

| Peça | Onde | Serve para |
|---|---|---|
| Envio de arquivo (XEP-0363, PUT) e OMEMO de arquivo (XEP-0454) | `session.rs` `send_file`, `upload.rs` | envio de figurinha e de GIF |
| Download e decifra de `aesgcm://`, com cache em `prose\Arquivos` | `main.rs` `encrypted_media_xaml` | figurinha recebida com OMEMO |
| Foto no balão (`<Image Source=…>`) | `main.rs` `body_xaml` | base do desenho da figurinha |
| Conector próprio, que vê **todos** os stanzas, de entrada e de saída | `connector.rs` (já corrige o `prekey` do Monal) | ler e pôr o `<sticker/>` sem mexer no Prose |
| `image` 0.25 | `Cargo.toml` | recortar e gerar o PNG 512×512 |
| Cliente HTTPS que funciona no Lumia | `upload::get` | APIs do GIPHY e do KLIPY |

## 3. O que falta, e como fazer sem mexer no Prose

O Prose não guarda o `<sticker/>` na mensagem nem deixa pôr elementos extras no envio. Por isso as
duas pontas ficam no nosso conector.

### 3.1 Receber

- O conector procura `<sticker xmlns='urn:xmpp:stickers:0'/>` em todo `<message>` que chega,
  inclusive dentro de cópias (carbons) e do histórico (MAM, `<result><forwarded>`).
- **Em texto claro:** guarda a URL do corpo ou do OOB num conjunto persistido
  (`figurinhas-recebidas.txt`). O balão consulta pela URL.
- **Com OMEMO:** o corpo chega cifrado, então a URL não serve de chave. Nesse caso o conector guarda
  o `id` do stanza. Na tela, o id do Prose (`MessageId`) leva ao `remote_id` pelo banco do próprio
  Prose, lido como JSON, como já fazemos com `omemo_local_device`.
  - Isso ainda precisa ser conferido no banco: o nome da coleção e o formato da chave.
- **Desenho:**
  - sem balão, num quadrado de 128 px, com a imagem inteira dentro (`Stretch="Uniform"`);
  - hora e cadeado embaixo;
  - na lista de conversas e nas notificações aparece "🎭 Figurinha".
- **GIF animado:** o `Image` do XAML anima GIF a partir do Windows 10 1607, e o Lumia está na 1703.
  Falta conferir no aparelho se os GIFs que já chegam hoje estão animando.
- O `encrypted_media_xaml` hoje só abre imagem pela extensão. Para figurinha, decide pelos bytes.

### 3.2 Enviar

- O PNG ou GIF da biblioteca vai pelo `send_file`, **pulando o `shrink_photo`**, que hoje converte
  PNG acima de 400 KB em JPEG.
- O `<sticker/>` é posto pelo conector na saída:
  - antes de mandar, a sessão registra "a próxima mensagem para X é figurinha";
  - em texto claro, a mensagem é identificada pelo corpo, que é a URL;
  - com OMEMO, é a primeira `<message>` para X com `<encrypted>`, dentro de poucos segundos;
  - o elemento entra no stanza externo, fora do `<encrypted>`, como no iOS e no Android.
- Sem HTTP Upload no servidor, não envia: o Android faz o mesmo para não perder o marcador.

### 3.3 Biblioteca

- **Onde fica:** pasta `Figurinhas\`, com `<id>.png` ou `<id>.gif` e um `index.json`. Os campos são
  `id`, `created`, `lastUsed`, `favorite`, `sha256` e `format`, igual aos outros apps; `format`
  ausente quer dizer PNG.
- **Sem duplicata:** o `sha256` é calculado sobre os bytes.
- **Gravação segura:** o índice é escrito num arquivo temporário e depois renomeado. Um índice
  corrompido faz a biblioteca recomeçar vazia, e uma entrada sem arquivo é descartada.
- **"Salvar figurinha":** no menu de uma figurinha recebida. Grava no formato detectado pelos bytes,
  nunca tudo como `.png`, que é o erro que o iOS teve.
- **Tela da biblioteca:**
  - grade de 4 colunas, com as abas Favoritas e Todas;
  - tocar envia e fecha;
  - segurar abre Favoritar e Excluir;
  - entrada pelo botão de anexo e por um atalho no campo de texto quando ele está vazio, como no
    Android.

### 3.4 Seletor de GIF

- **Provedores:** GIPHY por padrão e KLIPY como segunda opção. A escolha fica no próprio seletor e
  nas Configurações.
- **Chaves:**
  - digitadas nas Configurações e guardadas no PasswordVault, nunca no git nem no pacote;
  - provedor sem chave não aparece.
- **Lista:** só "Em alta". A busca roda ao confirmar, não a cada letra. No máximo 3 páginas.
- **Cache:** o "em alta" fica salvo por provedor (`<provedor>-v3.json`), por 1 h no GIPHY e 6 h no
  KLIPY, e é embaralhado a cada abertura. Isso importa porque as duas chaves têm limite de
  **100 chamadas por hora para todos os usuários juntos**.
- **GIF enviado:** a primeira versão de até 2 MB (GIPHY: `original` → `downsized_*`; KLIPY: `hd` →
  `md` → `sm` → `xs`). A grade usa a versão pequena.
- **Interruptor "Figurinha":**
  - desligado toda vez que o seletor abre;
  - ligado, o GIF tocado vai na menor versão, é salvo na biblioteca e é enviado na hora como
    figurinha;
  - depois aparece o aviso "Figurinha salva".
- **Logs:** nunca registram a chave nem o termo buscado.
- **Atribuição:** "Powered by GIPHY" ou "Powered by KLIPY".

### 3.5 Criar figurinha a partir de uma foto

- **iOS e Android:** têm recorte com pinça e texto com contorno.
- **No Lumia, primeiro:** escolher a foto, recortar no centro em quadrado e gerar o PNG 512×512 com
  margem transparente (a foto ocupa 88%). O `image` já faz isso.
- **Texto na figurinha:** precisa desenhar fonte. Dá para fazer pelo Win2D/`RenderTargetBitmap` do
  próprio XAML. Fica para depois, se fizer falta.

## 4. Fases propostas

| Fase | Conteúdo | Tamanho | Depende de |
|---|---|---|---|
| **1. Receber** | detectar `<sticker/>`, figurinha sem balão em 128 px, GIF animado, "🎭 Figurinha" na lista e nas notificações, OMEMO | média | conferir o banco do Prose (§3.1) |
| **2. Biblioteca e envio** | "Salvar figurinha", tela da biblioteca, enviar com `<sticker/>` (texto claro e OMEMO), atalho no campo de texto | média | fase 1 |
| **3. Seletor de GIF** | GIPHY e KLIPY, cache, envio de GIF comum | média | chaves das APIs |
| **4. Figurinha de GIF e de foto** | interruptor no seletor, criar de foto com recorte automático | pequena | fases 2 e 3 |
| 5. Texto na figurinha | editor com texto e contorno | grande | opcional |

## 5. Como testar (cruzado com os outros apps)

1. Receber do iOS e do Android, com e sem OMEMO: aparece sem balão e, se for GIF, anima.
   Reabrindo o app (histórico/MAM), continua figurinha.
2. Enviar do Lumia: o iOS e o Android mostram como figurinha, com e sem OMEMO. Conferir o
   stanza no log.
3. "Salvar figurinha" duas vezes: uma entrada só.
4. Um PNG com transparência continua transparente do outro lado, e um GIF continua animado.
5. Conversations e Gajim: veem uma imagem comum.
6. Seletor: cache (reabrir não gasta chamada), busca, troca de provedor, provedor sem chave
   escondido.

## 6. Decisões em aberto

1. **Chaves do GIPHY e do KLIPY:** usar as mesmas do isaCloud, digitadas nas Configurações do
   Lumia? Elas dividem o limite de 100 chamadas por hora com os outros apps.
2. **Ordem:** começar pela fase 1 (receber) mesmo antes de enviar?
3. **Texto na figurinha:** entra ou fica para depois?
