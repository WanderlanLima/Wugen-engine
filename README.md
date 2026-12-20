<img src="brand/png/rugen-tile/rugen-tile-128.png" alt="Logo do motor" width="96" align="right">

# Wugen

Jogo de luta 2D para **Android** compatível com personagens e cenários de
M.U.G.E.N 1.1 e Ikemen GO. Escrito em Rust, gratuito e de código aberto.

[![APK Android](https://github.com/WanderlanLima/Wugen-engine/actions/workflows/android.yml/badge.svg)](https://github.com/WanderlanLima/Wugen-engine/actions/workflows/android.yml)
[![Testes](https://github.com/WanderlanLima/Wugen-engine/actions/workflows/ci.yml/badge.svg)](https://github.com/WanderlanLima/Wugen-engine/actions/workflows/ci.yml)

### [Baixar o APK](https://github.com/WanderlanLima/Wugen-engine/releases/download/android-latest/wugen-android.apk)

Android 8.0 ou mais novo, ARM de 64 bits. É o build mais recente do `main`,
em fase de teste.

![Tela de título do Wugen](docs/img/titulo.png)

## Como jogar

1. Instale o APK. O Android pede permissão para instalar de fora da Play Store.
2. Abra o jogo e toque no **+** da tela de título.
3. Escolha **Lutadores** ou **Cenários** e selecione os arquivos `.zip`, `.rgc`
   ou `.rgs`. Arquivos `.rar` precisam ser reempacotados como `.zip`.
4. Escolha um modo e lute.

O jogo não traz lutadores: use os seus. Os arquivos ficam em
`Android/data/io.github.wanderlanlima.wugen/files` e são apagados quando o
aplicativo é desinstalado.

## Controles

| Na tela | Função |
|---|---|
| Direcional à esquerda | Oito direções |
| `A` `B` `C` / `X` `Y` `Z` | Golpes do M.U.G.E.N |
| `S` | Sétimo botão (carregar energia, provocações) |
| `TAG` | Trocar de parceiro |
| `START` | Pausar |
| Toque e arraste | Escolher e rolar nos menus |

Gamepads Bluetooth e USB também são aceitos. Para mudar o pad, edite `[touch]`
em `rugen.toml`: `pad` (liga ou desliga), `scale` (tamanho) e `opacity`.

## O que tem

- Conteúdo de M.U.G.E.N 1.1 e Ikemen GO sem alterações (`.def` `.cns` `.cmd`
  `.air` `.sff` `.snd`).
- Arcade, VS, Arena, desafios, treino com lições e depurador de lutadores.
- Equipes Turns, Simul e Tag.
- Partidas online com rollback.
- Menus em português e outros idiomas, com dois temas.

## Estado do port

- [x] Motor compilado para Android
- [x] Pad na tela, gestos nos menus e gamepads
- [x] Importação pelo seletor de arquivos
- [x] APK gerado a cada mudança no `main`
- [ ] Validação em aparelhos reais: áudio, desempenho, gamepads, online
- [ ] Importação de `.rar`
- [ ] Ajuste do pad dentro das opções

Encontrou um problema? Guarde o log: `adb logcat -s RustStdoutStderr`.

## Para desenvolvedores

| Onde | O quê |
|---|---|
| [`android/`](android) | Projeto Gradle, Activity e manifesto |
| [`crates/app`](crates/app) | O jogo: telas, toque (`touch.rs`), ponte com o Android (`android.rs`) |
| [`crates/sim`](crates/sim) | Simulação determinística |
| [`crates/render`](crates/render), [`crates/audio`](crates/audio) | wgpu (Vulkan / OpenGL ES) e áudio |
| [`motif/`](motif) | Menus, fontes, temas e traduções |

- [BUILDING.md](BUILDING.md): gerar o APK e rodar os testes.
- [DESIGN.md](DESIGN.md): arquitetura do motor.
- [CONTRIBUTING.md](CONTRIBUTING.md): como contribuir.
- [HANDOFF.md](HANDOFF.md): o que foi medido no port e o que falta.

## Créditos e licença

O Wugen é um fork do [rugen](https://github.com/rugen-dev/rugen-engine), que
criou o motor. O nome e o logo do rugen ainda aparecem dentro do jogo.

Código sob MIT ou Apache-2.0, à sua escolha ([LICENSE-MIT](LICENSE-MIT),
[LICENSE-APACHE](LICENSE-APACHE)). O APK inclui arquivos base do M.U.G.E.N
1.1b1, da Elecbyte, sob CC BY-NC 3.0 (uso não comercial). O projeto não é
afiliado à Elecbyte.
