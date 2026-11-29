# Teste: qual TLS compila para o Lumia

Monta um cliente TLS completo (configuração, conexão e ClientHello) com cada
backend e compila no PC e para `thumbv7a-uwp-windows-msvc` (Lumia, ARM32).

```powershell
.\experiments\tls-check\build.ps1 -Feature rustcrypto -Arch arm   # ou pc; ring, aws, native
```

Logs completos em `logs/tls/<backend>-<pc|arm>.log`.

## Resultado (2026-11-15, rustc 1.102.0-nightly 2026-11-13, SDK 10.0.22621)

| Backend | PC | ARM32 (Lumia) | Motivo da falha |
| --- | --- | --- | --- |
| `rustls` + `rustls-rustcrypto` 0.0.2-alpha | ok (ClientHello 237 bytes) | **ok** (binário ARM 0x01C4) | — |
| `rustls` + `ring` 0.17.14 | ok | falhou | O assembly ARM32 do ring usa sintaxe GNU; o MSVC não monta (`x25519-asm-arm.o` não é gerado). |
| `rustls` + `aws-lc-rs` | ok (ClientHello 247 bytes) | falhou | Link: faltam as funções AES em assembly para ARM32 (`aes_hw_*`). |
| `native-tls` (Schannel) | ok | falhou | `windows-sys` 0.61 não define `MEMORY_BASIC_INFORMATION` para ARM32 — o mesmo problema que bloqueia o Prose. |

## Decisão

Usar **`rustls` + `rustls-rustcrypto`**: único que compila e linka para o Lumia,
e é Rust puro (não depende de assembly nem do `windows-sys`).

Cuidados:

- `rustls-rustcrypto` é **alpha** e não foi auditado. Serve para o spike e para
  testes; antes de uso real, reavaliar (ou corrigir o `ring` / `windows-sys`).
## Resultado no aparelho (2026-11-15)

`crates/lumia-app` (release) no Lumia 640 XL (RM-1067, Windows 10 Mobile 1703,
build 10.0.15063.1868, Snapdragon 400), Wi-Fi da rede de casa, contra o Prosody 13
do servidor de casa, certificado ECDSA P-256 verificado pela CA embutida:

| Medida | Tempo |
| --- | --- |
| Conexão TCP | 11 ms |
| Handshake TLS 1.3 (`TLS13_AES_128_GCM_SHA256`) | 29 ms |
| Total (TCP, stream, STARTTLS, handshake, features dentro do TLS) | 94 ms |

Conclusão: a criptografia em Rust puro não é gargalo no aparelho. O `getrandom`
(BCryptGenRandom/ProcessPrng) funcionou no AppContainer. O log do Prosody
confirma `TLSv1.3 with TLS_AES_128_GCM_SHA256` vindo de 10.0.0.23.

Dentro do TLS o Prosody oferece `SCRAM-SHA-1-PLUS` (channel binding), que o
cliente ainda não implementa.

## Pista para o Prose e o `native-tls`

Dois bloqueios diferentes (Prose via `tokio`/`socket2`/`ipconfig`, e `native-tls`)
têm a mesma causa: o `windows-sys` gera alguns structs só para x86, x86_64 e
aarch64. Um `[patch.crates-io]` do `windows-sys` que inclua `target_arch = "arm"`
nesses `cfg` destravaria os dois. Vale testar depois.
