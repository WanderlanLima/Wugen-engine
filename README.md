<p align="center">
  <img src="docs/img/banner.png" alt="Wugen: seus personagens de M.U.G.E.N lutando no seu Android">
</p>

<p align="center">
  <a href="https://github.com/WanderlanLima/Wugen-engine/releases/download/android-latest/wugen-android.apk"><img src="docs/img/botao.png" alt="Baixar o APK" width="380"></a>
</p>

<p align="center">
  Grátis e de código aberto · Android 8.0 ou mais novo · ARM de 64 bits · em fase de teste
</p>

<p align="center">
  <a href="https://github.com/WanderlanLima/Wugen-engine/actions/workflows/android.yml"><img src="https://github.com/WanderlanLima/Wugen-engine/actions/workflows/android.yml/badge.svg" alt="APK Android"></a>
  <a href="https://github.com/WanderlanLima/Wugen-engine/actions/workflows/ci.yml"><img src="https://github.com/WanderlanLima/Wugen-engine/actions/workflows/ci.yml/badge.svg" alt="Testes"></a>
</p>

O Wugen é um jogo de luta que roda personagens e cenários de **M.U.G.E.N 1.1**
e **Ikemen GO** sem conversão manual. Você traz o conteúdo, ele cuida do resto.

## Modos de jogo

| Sozinho | Com alguém | Para melhorar |
|---|---|---|
| **Arcade**: uma escada de oponentes | **VS**: um contra um ou em equipes | **Treino**: lições feitas dos golpes de cada personagem |
| **Desafios**: Survival, Boss Rush e Time Attack | **Equipes**: Turns, Simul e Tag | **Depurador**: quadros, estados e caixas de colisão |
| **Arena**: plataformas, vidas e itens | **Online**: partidas com rollback | **Replays**: reveja suas lutas |

## Visuais

| Shonen Ink | Dojo |
|---|---|
| ![Tela de título no tema Shonen Ink](docs/img/tema-ink.png) | ![Tela de título no tema Dojo](docs/img/tema-dojo.png) |
| **Clash** | **Clash, tela de prática** |
| ![Tela de título no tema Clash](docs/img/tema-clash.jpg) | ![Tela de prática no tema Clash](docs/img/tema-clash-pratica.jpg) |
| **Rift** | **Rift, tela de prática** |
| ![Tela de título no tema Rift](docs/img/tema-rift.jpg) | ![Tela de prática no tema Rift](docs/img/tema-rift-pratica.jpg) |
| **Strike** | **Strike, tela de prática** |
| ![Tela de título no tema Strike](docs/img/tema-strike.jpg) | ![Tela de prática no tema Strike](docs/img/tema-strike-pratica.jpg) |

O Clash é o tema de quem instala o jogo agora. Ele muda também a luta: barras, avisos e os botões da tela. O Rift faz o mesmo e foi desenhado
para o toque: menu em blocos, linhas e células maiores. Troque em
**Opções › Interface**. Os menus estão em português e em outros idiomas. O Strike também: o lutador ocupa um lado inteiro da tela e o elenco fica em cartões com nome, uma fileira por universo.

## Comece em três passos

1. **Instale** o APK. O Android pede permissão para instalar de fora da Play
   Store.
2. **Crie a pasta.** Na primeira abertura, o jogo pede acesso aos arquivos e
   cria a pasta `Wugen` no armazenamento interno.
3. **Coloque seu conteúdo** nela com qualquer gerenciador de arquivos, ou use o
   **+** da tela de título.

| Pasta | O que vai nela |
|---|---|
| `chars` | Personagens: `.zip`, `.rgc` ou pastas |
| `stages` | Cenários: `.zip`, `.rgs` ou pastas |
| `music` | Músicas: `.mp3`, `.ogg`, `.wav` ou `.flac` |
| `themes` | Temas dos menus |
| `data` | Sua própria pasta `data` do M.U.G.E.N (opcional) |
| `replays` | Lutas salvas pelo jogo |

> [!NOTE]
> O jogo não traz personagens. Arquivos `.rar` precisam ser reempacotados como
> `.zip`. A pasta `Wugen` continua no aparelho se você desinstalar o aplicativo.

<details>
<summary><b>Como as músicas são escolhidas</b></summary>

- Arquivos chamados `title`, `select` e `vs` tocam nessas telas.
- Os outros tocam nas lutas em cenários sem música própria.
- Se um cenário pede um arquivo que falta, o jogo procura esse nome em `music`.

</details>

## Controles

![Pad na tela: direcional à esquerda, golpes à direita e START no centro](docs/img/controles.png)

Nos menus, toque para escolher e arraste para rolar. Gamepads Bluetooth e USB
também são aceitos, e o pad da tela some enquanto você usa um.

Para ajustar o pad, edite `[touch]` em `Wugen/rugen.toml`: `pad` liga ou
desliga, `scale` muda o tamanho e `opacity` a transparência (também no editor de
botões, para todos ou só para o selecionado).

## Catálogo

Em **Catálogo**, no menu inicial, estão os lutadores, cenários e músicas
publicados neste projeto. Toque em um para baixar, ou em **Baixar tudo**.

Não é preciso baixar antes: lutadores e cenários do catálogo também aparecem na
tela de escolha, com uma seta no canto. Escolha um e ele é baixado na hora; a
luta começa quando chegar.

**Para publicar conteúdo** (só quem cuida do projeto): no repositório
[Wugen-conteudo](https://github.com/WanderlanLima/Wugen-conteudo), abra o release
`conteudo`, toque em editar, anexe os arquivos (`.zip`, `.rar`, `.7z`, `.rgc`, `.rgs`,
`.mp3`, `.ogg`, `.wav` ou `.flac`) e salve. O workflow **Catálogo** converte,
testa e publica a lista. O resumo da execução mostra o que não entrou e por quê.
Para tirar algo do jogo, apague o arquivo do mesmo release. Para trocar, apague
o antigo e anexe o novo com o mesmo nome.

**Universos da tela de escolha:** anexe ao mesmo release um `universos.txt`, uma
linha por universo. Vale o nome do arquivo, o id ou o nome que aparece no jogo.
Um universo novo é criado na hora; um que já existe recebe os lutadores.

```
# linhas com # são anotações
SMASH LEAGUE: Kaito, Ryo
DRAGON BALL: GokuNovo
```

## Jogar com outra pessoa

**Pela internet:** em **Online**, entre no servidor oficial do
[rugen](https://rugen.dev), crie uma conta e abra uma sala. Vale também contra
quem joga o rugen no computador. A luta vai direto de um aparelho para o outro
e, se a rede não deixar, passa por um intermediário.

**No mesmo Wi-Fi, sem servidor:** em **Online › LAN / IP Direto**:

1. Um fica como **Host** e toca em **Escolher lutadores e cenário**. O outro
   toca em **Entrar**.
2. Cada um digita o endereço que aparece na tela do outro e toca em **Start**.

Não é preciso ter os mesmos lutadores: o que faltar para quem entra, lutador ou
cenário, o aparelho do host envia antes da luta. Todas as lutas online usam
rollback. Não saia do aplicativo durante a luta: o Android
pode congelá-lo.

## Atualizações

Quando sai uma versão nova, o jogo avisa na tela de título, baixa e abre a
instalação. Para verificar na hora, vá em **Opções › Atualização**.

Versões até a 0.8.0.4 precisam ser desinstaladas antes, porque a assinatura mudou
na 0.8.0.5. A pasta `Wugen` continua no aparelho.

## Andamento

- [x] Motor compilado como aplicativo Android
- [x] Pad na tela, gestos e gamepads
- [x] Pasta `Wugen` e importação pelo **+**
- [x] Aviso de versão nova e instalação dentro do jogo
- [x] Identidade própria
- [x] Assinatura fixa, para atualizar sem reinstalar
- [ ] Validação em aparelhos reais: áudio, desempenho, gamepads e online
- [ ] Importação de `.rar`
- [ ] Ajuste do pad dentro das opções

Achou um problema? Abra o jogo com o aparelho ligado ao computador e guarde a
saída de `adb logcat -s RustStdoutStderr AndroidRuntime`.

<details>
<summary><b>Para desenvolvedores</b></summary>

O motor é escrito em Rust e desenha com wgpu (Vulkan ou OpenGL ES). A
simulação é determinística, o que permite replays e rollback.

| Onde | O quê |
|---|---|
| [`android/`](android) | Projeto Gradle, telas de permissão e atualizador |
| [`crates/app`](crates/app) | Menus, lutas, toque e ponte com o Android |
| [`crates/sim`](crates/sim) | Simulação |
| [`crates/render`](crates/render), [`crates/audio`](crates/audio) | Vídeo e som |
| [`motif/`](motif) | Temas, fontes e traduções |
| [`brand/`](brand) | Símbolo e ícones |

[Gerar o APK](BUILDING.md) · [Arquitetura](DESIGN.md) ·
[Contribuir](CONTRIBUTING.md) · [Estado do port](HANDOFF.md)

</details>

## Créditos e licença

O Wugen é um fork do [rugen](https://github.com/rugen-dev/rugen-engine), que
criou o motor. Arquivos como `rugen.toml` e o servidor online mantêm o nome
original por compatibilidade.

Código sob MIT ou Apache-2.0, à sua escolha ([MIT](LICENSE-MIT),
[Apache-2.0](LICENSE-APACHE)). O APK inclui arquivos base do M.U.G.E.N 1.1b1, da
Elecbyte, sob CC BY-NC 3.0: uso não comercial. O projeto não é afiliado à
Elecbyte.
