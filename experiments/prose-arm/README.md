# Experimento: Prose no ARM32 com windows-sys corrigido

Pergunta: o `prose-core-client` compila para `thumbv7a-uwp-windows-msvc` se o
`windows-sys` deixar o ARM32 usar as definições de 32 bits do x86?

Como rodar: `scripts\check-prose.ps1 -PatchWindowsSys` (o patch é gerado por
`scripts/prose/patch-windows-sys.ps1` em `target\patched` e passado ao cargo com `--config`).

## Resultado (2026-11-16, prose-core-client b4826da, rustc 1.102.0-nightly)

Sem patch: 6 de 15. Com o patch: 8 de 15. **Com o patch + `protoc`: 11 de 15.**

O `prose-core-client` inteiro compila para ARM32, incluindo `tokio`, `mio`,
`socket2`, `hickory-resolver` (DNS/SRV), `rustls`, `rusqlite` e o `libsignal`
(OMEMO). O `protoc` portátil fica em `target/tools/protoc/bin` (fora do git);
o script o usa sozinho.

| Crate | Resultado | Causa |
| --- | --- | --- |
| common, prose-core-client, prose-core-integration-tests, prose-markup, prose-proc-macros, prose-sdk-ffi, prose-store, prose-store-integration-tests, prose-utils, prose-wasm-utils, prose-xmpp | compilou | |
| prose-core-client-cli | falhou no link | `sqlite3.lib` não existe: o `rusqlite` espera um SQLite do sistema (dá para usar o SQLite embutido, feature `bundled`, ou o `winsqlite3` do Windows) |
| xmpp-client | falhou no link | 38 símbolos do `aws-lc` faltando (`aes_hw_*`, `ChaCha20_*_neon`...): o assembly dele não é gerado para ARM32 |
| prose-sdk-js | falhou | só serve para WebAssembly (navegador); irrelevante no Lumia |
| xtask | falhou | `ring` (ferramenta de desenvolvimento do Prose); irrelevante no Lumia |

## tokio no aparelho (2026-11-16): 6 de 6

Dúvida: o `mio` (rede do tokio) usa o dispositivo AFD do Windows, que poderia
ser bloqueado pelo sandbox (AppContainer) do UWP. O app `tokio-check`
(`scripts\package-uwp.ps1 -App tokio-check`) testou no Lumia 640 XL:

| Teste | Resultado |
| --- | --- |
| Runtime `current_thread` | ok (0 ms) |
| Timer de 100 ms | ok (112 ms) |
| DNS `xmpp.social.br` | ok (33 ms) |
| TCP + cabeçalho XMPP no Prosody de casa | ok (conecta em 3 ms, 552 bytes em 5 ms, STARTTLS) |
| TCP + cabeçalho XMPP em `xmpp.social.br` | ok (conecta em 13 ms, 415 bytes em 22 ms) |
| Runtime `multi_thread` (2 threads) | ok |

O tokio funciona no sandbox do UWP: o caminho do Prose está aberto.

## Login com o Prose no aparelho (2026-11-16): 6 de 6

App `prose-login` (`scripts\package-uwp.ps1 -App prose-login`, 5,7 MB). Para
linkar:

- `scripts/prose/patch-tokio-xmpp.ps1`: cópia do `tokio-xmpp` com o `tokio-rustls` sem as
  opções padrão (que escolhiam o `aws-lc`); o app registra o
  `rustls-rustcrypto` como provedor do processo antes de conectar;
- SQLite embutido (`libsqlite3-sys` com `bundled`) e `SQLITE_OS_WINRT=1`;
- o `prose-login` entra nos `members` do workspace do Prose (o `build.ps1`
  faz isso na cópia em `third_party`), para herdar as dependências dele.

Resultado no Lumia 640 XL, conta `xmpp.social.br`:

| Passo | Resultado |
| --- | --- |
| Provedor TLS | `rustls-rustcrypto` registrado |
| Banco SQLite do Prose | aberto em 220 ms |
| Cliente com OMEMO (libsignal) | montado |
| Login (SRV, STARTTLS, SCRAM, bind) | conectado em 1324 ms |
| Lista de contatos | 1 contato, com presença ("Available") |
| 20 s online | 2 eventos entregues pelo Prose |

## Conversa com o Prose no aparelho (2026-11-16)

> O `prose-chat` virou o app oficial **RedstoneChat** (`apps/redstone-chat`)
> em 2026-11-16; os patches e o build foram para `scripts/prose`.

App `prose-chat`: a tela XAML do
`xmpp-chat` com o Prose como motor. O `src/session.rs` (`ProseSession`) traduz
os avisos do Prose (`ClientEvent`) em eventos simples para a tela, no mesmo
formato da `Session` do `xmpp-probe`.

No Lumia 640 XL, conta `xmpp.social.br`, conversando com o Gajim
(`isacloud.im`):

- login pelo Prose, lista de contatos com presença ("online");
- Para preenchido sozinho com o contato;
- mensagens do Lumia chegaram ao Gajim e as respostas do Gajim chegaram ao
  Lumia, na ordem;
- apagar e acender a tela: a conversa continua (depois da correção do
  `OnLaunched` em `crates/lumia-app/src/xaml.rs`; antes, reabrir pelo bloco
  montava a tela de novo e trocava a conexão);
- histórico ao abrir: as últimas mensagens da conversa aparecem antes de
  `--- agora ---`, incluindo as de sessões anteriores (do app antigo, via MAM);
- pedido de presença com o app aberto: painel com "Aceitar"/"Recusar" aparece
  na hora e o Aceitar é confirmado. Para isso a sessão confere os pedidos
  também quando o contato muda (o aviso específico do Prose não bastava: o
  repositório dele, em memória, ignora pedido repetido do mesmo contato);
- lista de conversas tocável (ListView pela ABI do WinRT) e uma conversa por
  contato: abrir pela lista, voltar, mensagens novas contadas na lista,
  conversa nova com outro endereço e `/pedir` para ele.

## Limitações conhecidas

- Só servidores com certificado público: o `tokio-xmpp` usa as CAs do
  `webpki-roots`; o servidor de casa (CA própria) precisaria de outro ajuste.
- `rustls-rustcrypto` é alpha e não auditado (o mesmo cuidado do xmpp-probe).
- Os patches (`windows-sys`, `tokio-xmpp`) precisam ser refeitos se o Prose
  atualizar essas dependências.
- O OMEMO só foi montado; ainda não cifrou nem decifrou mensagens no aparelho.
