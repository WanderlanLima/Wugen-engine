# HANDOFF: port para Android

Pedido: "Quero criar um port para Android do meu fork" (WanderlanLima/Wugen-engine, base `e57b9b4`).

## Medido (20/12/2026, Linux, rustc 1.97.0)

| Checagem | Resultado |
|---|---|
| `cargo fmt --all --check`, `cargo clippy --workspace --all-targets -- -D warnings` | 0 |
| `cargo test --workspace` | 0 (556 ok, 8 ignorados) |
| `cargo rustc -p rugen --lib --crate-type cdylib --target aarch64-linux-android` (std compilada da fonte, objetos C/C++ vazios) | 0; exporta `android_main`, `ANativeActivity_onCreate` e os 9 `Java_dev_rugen_android_RugenActivity_native*` |
| `javac` da Activity contra android.jar API 23 (cópia com `getLocales()` trocado por `locale`) | 0 |
| Scripts Gradle com um plugin Android simulado | 0; tarefas `bundleAssets` e `cargo_arm64_v8a` rodam |
| Toque no desktop (`RUGEN_TOUCH=1`, Xvfb, llvmpipe): menu, pad, pausa, voltar | visto em captura |
| Soltar e recriar a surface no meio do jogo, em Vulkan e GL (gancho temporário, já removido) | continuou desenhando |

## Não verificado neste ambiente

- APK real: NDK, AGP e Maven estavam bloqueados no ambiente. O link com zstd, ring e oboe reais só acontece no workflow `APK Android`.
- Qualquer comportamento em aparelho: áudio, gamepads, seletor de arquivos, diálogo de texto, desempenho, online.
- As partidas de teste usaram um `common1.cns` mínimo escrito à mão, não o da Elecbyte.

## Pontos de entrada

- `crates/app/src/android.rs`: `android_main`, JNI. `android/app/src/main/java/.../RugenActivity.java`: o outro lado.
- `crates/app/src/touch.rs`: pad e gestos. `game.rs`: `finger`, `host_events`, `suspended`, `resumed`.
- `crates/render/src/lib.rs`: `drop_surface`, `attach_surface`.
- `android/app/build.gradle`, `.github/workflows/android.yml`.

## Próximo passo

1. Instalar o APK de `android-latest`, rodar `adb logcat -s RustStdoutStderr` e conferir a linha `render: adapter ...`.
2. Importar um lutador `.zip` pelo `+`, lutar, apertar Home no meio e voltar.
3. Criar a keystore definitiva antes de distribuir: sem ela cada build exige desinstalar o anterior.

## Pasta Wugen e atualizações (20/12/2026)

- `SetupActivity` (processo próprio) pede a permissão e cria `Wugen/`; `Storage` escolhe a raiz e move o conteúdo antigo.
- `Updater` lê `update.json` do release `android-latest`, confere o SHA-256 e entrega o APK ao instalador do Android.
- Medido: testes no Linux com raiz e assets separados, luta a partir de um `.zip` na pasta; compilação do Java e lint no CI.
- Falta em aparelho: as telas de permissão (Android 8 a 10 e 11+), a migração do conteúdo e uma atualização de verdade.
- Keystore fixa nos secrets desde a 0.8.0.5 (certificado SHA-256 `427345524b94c724...`). APKs anteriores precisam ser desinstalados.

## Online (20/12/2026)

- O APK leva a chave pública de `play.rugen.dev`. Ela foi conferida com uma assinatura real de `/v1/identity` sobre um nonce nosso.
- `lan.rs`: o encontro LAN roda numa thread; as impressões digitais dos lutadores e do cenário vão nas regras do anfitrião, e o convidado responde se tem os arquivos.
- Medido: duas cópias no Linux, pela tela e só com toque, conectaram e lutaram; com um lutador diferente, as duas avisaram.
- `lanfiles.rs`: o host envia ao convidado, por TCP na mesma porta, o lutador ou cenário que falta. A biblioteca recalcula a impressão digital antes de guardar em `cache/net`.
- Medido no Linux: convidado sem lutadores e sem o cenário recebeu os dois e lutou; envio interrompido no meio avisa e não deixa arquivo; lutador ainda em conversão não trava a tela.
- Falta: conta, sala e luta no servidor oficial, e LAN (com envio) entre dois aparelhos.

## Catálogo (20/12/2026)

- O conteúdo fica no repositório `Wugen-conteudo`, para uma denúncia não derrubar o jogo. O dono anexa arquivos ao release `conteudo` (ou `conteudo-2`...) de lá. `scripts/catalog.py` (daqui), no workflow Catálogo (de lá), converte com `rugen catalog-item` e publica no release `catalogo`: `.rgc`/`.rgs`, pacotes de retratos (`art-*.zip`) e `catalog.json`. Músicas são baixadas direto do `conteudo`.
- No jogo: `catalog.rs` (lista, downloads, SHA-256), `catalogscreen.rs` (a página), `prepare.rs` (estados `Remote` e `Fetching`; escolher um item dispara o download e a luta espera).
- `WUGEN_CATALOG=<url>` troca o endereço; `catalog.py local` monta um catálogo de uma pasta para testar.
- Medido no Linux: download pela página e pela escolha até a luta, nos dois temas; desistência no meio; queda do servidor; sem conexão; 1.100 itens a 60 quadros por segundo. Publicação testada com um `gh` simulado.
- Falta: um envio real ao release `conteudo` e o download em um aparelho.

## Direção

O projeto é só para Android. Os pacotes de desktop saíram; o alvo Linux ficou para desenvolver e testar.
