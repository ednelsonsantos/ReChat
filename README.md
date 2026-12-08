# RedstoneChat

Cliente XMPP para Windows 10 Mobile (Lumia), escrito em Rust. O nome homenageia
o "Redstone", codinome das versões do Windows 10 Mobile.

**[Baixar a versão mais recente](https://github.com/ednelsonsantos/ReChat/releases/latest)** ·
[Como instalar](#instalar) · [Como compilar](#compilar) · [Tutorial de uso](docs/tutorial.md)

| Entrar na conta | Lista de conversas | Voz e OMEMO | Bloco na tela inicial |
| :---: | :---: | :---: | :---: |
| <img src="prints-teste/publicas/p22-entrar-no-redstonechat.png" alt="Entrar na conta" width="190"> | <img src="prints-teste/publicas/p47-lista-com-omemo.png" alt="Lista de conversas" width="190"> | <img src="prints-teste/publicas/18-voz-e-barra-nova.png" alt="Voz e OMEMO" width="190"> | <img src="prints-teste/publicas/p27-bloco-ao-vivo.png" alt="Bloco na tela inicial" width="190"> |

Os nomes e endereços nos prints são fictícios. Mais telas na [galeria de prints](prints-teste/publicas/README.md).

## O que o app faz

| Área | Recursos |
| --- | --- |
| Conta | Login com SRV, STARTTLS e SCRAM, senha no cofre do Windows, nome, foto, status e até 2 contas (em aparelhos com 1 GB de memória ou mais). |
| Conversas | Histórico local e do servidor, cópias entre aparelhos, "digitando", ✓ e ✓✓, editar, retirar, responder, reações, encaminhar, busca, formatação e prévia de links. |
| Mídia | Fotos, câmera, arquivos, mensagem de voz e figurinhas. |
| Salas | Entrar, procurar, salas salvas, senha e avisos por sala. |
| Privacidade | Criptografia OMEMO, bloquear contato e mensagens de desconhecidos separadas em CONVITES. |
| Lumia | Notificações, bloco com não lidas, avisos com o app fechado e retomada de sessão: sair do app e voltar, ou perder a rede, não recarrega as salas. |

Conversa com Gajim, Conversations, Monal, isaCloud e outros clientes XMPP.

## Requisitos e limitações

- Windows 10 Mobile 1703 (build 15063) ou mais novo, em aparelho ARM32.
- Testado só no Lumia 640 XL. O servidor precisa de certificado público.
- O pacote das releases não tem a busca de GIF: ela precisa de chaves de API
  próprias, que só entram em quem compila. GIFs recebidos funcionam.
- Vídeos recebidos ainda não tocam dentro do app.
- Erro `0x80073CFD` na instalação: o Windows do aparelho é mais antigo que o 1703.
  Erro `0x80073CF3`: faltou o VCLibs (ARM) como dependência.
- É um projeto em teste, fora da loja, assinado com um certificado de teste.
  O que já foi validado está no [CHANGELOG](CHANGELOG.md).

## Instalar

Não precisa compilar nada.

1. Baixe o `.appx` da [release mais recente](https://github.com/ednelsonsantos/ReChat/releases/latest).
2. No Lumia, em *Configurações > Atualização e segurança > Para desenvolvedores*,
   ligue o **Modo de desenvolvedor**, a **Descoberta de dispositivo** e o
   **Portal de Dispositivos**.
3. No navegador do PC, abra o endereço que o Portal mostra (`https://<ip-do-lumia>`)
   e faça o pareamento.
4. Em *Apps manager > Install app*, escolha o `.appx`.
5. **Na primeira instalação**, acrescente como dependência o
   `Microsoft.VCLibs.arm.14.00.appx` (14.0.33519 ou mais novo). Ele vem com as
   ferramentas de UWP do Visual Studio, nesta pasta do PC:
   `C:\Program Files (x86)\Microsoft SDKs\Windows Kits\10\ExtensionSDKs\Microsoft.VCLibs\14.0\Appx\Retail\arm`.

Para atualizar, instale o pacote novo por cima: contas e conversas são mantidas.
O [tutorial](docs/tutorial.md) explica o uso do app.

## Compilar

O build é feito no Windows 10 ou 11 e gera um `.appx` para o Lumia. Precisa do
**winget** e de uns 10 GB livres.

1. Baixe o código:

   ```powershell
   git clone https://github.com/ednelsonsantos/ReChat.git
   cd ReChat
   ```

2. Instale as dependências (Visual Studio Build Tools com MSVC ARM32, SDK
   10.0.22621, Rust nightly e o Prose no commit testado, em `third_party/`):

   ```powershell
   powershell -ExecutionPolicy Bypass -File .\scripts\setup.ps1
   ```

   O instalador do Visual Studio pede permissão de administrador. Se faltar algum
   componente, importe o `.vsconfig` pelo Visual Studio Installer.

3. Baixe o **protoc** (`protoc-<versão>-win64.zip`) em
   [protobuf/releases](https://github.com/protocolbuffers/protobuf/releases) e
   extraia em `target\tools\protoc`. O executável deve ficar em
   `target\tools\protoc\bin\protoc.exe`.

4. Confira o ambiente e gere o pacote:

   ```powershell
   powershell -ExecutionPolicy Bypass -File .\scripts\check-env.ps1
   powershell -ExecutionPolicy Bypass -File .\scripts\package-uwp.ps1
   ```

O pacote sai em `target\appx\thumbv7a\RedstoneChat_<versão>_arm.appx`. O script
cria um certificado de teste no seu usuário do Windows na primeira vez e mostra
no fim o caminho do VCLibs. Instale como na [seção acima](#instalar).

No VS Code, as tarefas **1**, **2** e **12** fazem os passos 2 e 4.

### Busca de GIF (opcional)

Sem chaves, o app compila e os botões de GIF não aparecem. Para ter a busca, crie
as suas chaves na GIPHY e na KLIPY e informe no build, pelas variáveis
`GIPHY_API_KEY` e `KLIPY_API_KEY` ou por um arquivo `apis-key.txt` na raiz, com
uma chave por linha seguida do nome do serviço:

```
SUA_CHAVE giphy
SUA_CHAVE klipy
```

### Distribuir um pacote seu

Chaves e caminhos do PC ficam no binário e podem ser extraídos. Para distribuir:

```powershell
powershell -ExecutionPolicy Bypass -File .\scripts\package-uwp.ps1 -Publico
```

Ele compila sem as chaves e sem os caminhos, confere o binário antes de empacotar
e gera um arquivo terminado em `_publico.appx`. Veja também as [licenças](#licenças).

## Como é feito

- `apps/redstone-chat`: o app, com tela XAML feita direto pela ABI do WinRT.
- `crates/lumia-app`: WinRT, XAML, notificações e a conexão em segundo plano.
- `crates/xmpp-probe`: a sonda XMPP usada nos primeiros testes.
- `experiments`: testes de compatibilidade com o Lumia.
- `scripts`: instalação, verificação e builds. `scripts/prose` tem os ajustes que
  fazem o [Prose](https://github.com/prose-im/prose-core-client), o motor XMPP,
  compilar para ARM32.
- `server`: um Prosody de teste em Docker. Aceita login sem TLS, então use só em
  rede isolada.

Os alvos `*-uwp-windows-msvc` são Tier 3 no Rust, por isso o nightly com
`-Z build-std`. O SDK fica no 22621 porque o 26100 removeu as bibliotecas ARM32.

O que está pronto e o que vem depois: [ROADMAP](ROADMAP.md).

## Relatar um problema

Abra uma [issue](https://github.com/ednelsonsantos/ReChat/issues) com a versão
do pacote e o modelo do aparelho. **Não publique o log inteiro:** ele não guarda
senhas nem o texto das mensagens, mas traz o seu endereço, os dos seus contatos,
as suas salas e a impressão digital do OMEMO. Mande só o trecho do problema, com
os endereços trocados.

## Licenças

O código deste repositório está sob a **Mozilla Public License 2.0**
([LICENSE](LICENSE)): quem distribuir uma versão modificada de um arquivo mantém
esse arquivo aberto sob a MPL-2.0.

O **pacote compilado** inclui a [libsignal](https://github.com/signalapp/libsignal)
(v0.41.2, usada pelo OMEMO), que está sob a **GNU AGPL-3.0**. Por isso o `.appx`,
como conjunto, é distribuído nos termos da AGPL-3.0, sem garantia. O código
correspondente é este repositório, no commit da release, mais as dependências nas
versões que os scripts baixam.

As demais dependências e o texto da AGPL estão em
[THIRD-PARTY.md](THIRD-PARTY.md) e [LICENSES/AGPL-3.0.txt](LICENSES/AGPL-3.0.txt).

Copyright (c) 2026 Ednelson dos santos.
