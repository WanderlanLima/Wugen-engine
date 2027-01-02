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
- Universos (23/12/2026): `universos.txt` no release `conteudo` (`NOME: a, b`) vira `universes` no `catalog.json` (`catalog.py`, `apply_groups`). Ordem de força: lista de fábrica, catálogo, `universes.json` do jogador. Versões antigas do jogo ignoram o campo. O workflow usa o script da main daqui, sem mudança lá.
- Um lutador trocado no release não atualiza quem já o baixou: o jogo compara só o id (`look_installed`).
- Versão nova (23/12/2026): `catalog.py` guarda em `was` o começo do SHA-256 das versões que cada item substituiu (`name_old`; `REPLACED` traz os doze trocados antes disso). O jogo só oferece ATUALIZAR quando o arquivo do jogador é uma dessas versões (`Catalog::look_outdated`, hashes guardados em `cache/catalog/seen.json`); arquivo próprio nunca é trocado. O aviso usa a etiqueta de atualização da tela inicial, depois do aviso de versão do jogo. Só a página CATÁLOGO atualiza; escolher o lutador para uma luta, não. As telas saem de `inkscreens`/`dojoscreens`.
- `WUGEN_CATALOG=<url>` troca o endereço; `catalog.py local` monta um catálogo de uma pasta para testar.
- Medido no Linux: download pela página e pela escolha até a luta, nos dois temas; desistência no meio; queda do servidor; sem conexão; 1.100 itens a 60 quadros por segundo. Publicação testada com um `gh` simulado.
- Falta: um envio real ao release `conteudo` e o download em um aparelho.

## Direção

O projeto é só para Android. Os pacotes de desktop saíram; o alvo Linux ficou para desenvolver e testar.

## Seleção e torneio: estado e planejamento (21/12/2026)

### Feito e publicado

- `34a1418`: botões `<` `>` da seleção maiores (52×36), CONFIRMAR em área livre (abaixo do VS, acima das dicas) nos temas ink e dojo. Tap no cartão só mostra o lutador; CONFIRMAR escolhe.
- `bad764b`: modo TORNEIO no menu de título, depois de CHALLENGE. Chave de 8 com terceiro lugar; as lutas do P1 são as da corrida, as outras são sorteadas 50/50. Lógica em `crates/app/src/tournament.rs`, ligação em `challenge.rs` (`Run.bracket`) e `game.rs` (`start_run`, `run_fight`).
- APK `android-latest` build 14 (versionCode 8000014, commit `bad764b`) contém tudo isso: conferido baixando o APK e lendo `assets/rugen-assets.zip`.
- Medido no Linux: 208 testes do `rugen` (inclui a checagem de idiomas e os testes da chave), `cargo fmt --check` ok.

### Não verificado

- Nada em aparelho: a tela nova, o botão no tamanho certo e a posição do CONFIRMAR, e a entrada TORNEIO no menu (a lista de itens do título ainda não foi vista rodando).
- Traduções de `[cup]` revisadas só em pt-BR e en.
- Clippy `-D warnings` falha em `play.rs:3338` e `training.rs:1015` também no HEAD (anterior às mudanças).

### Por que "nada mudou" no aparelho (hipóteses, em ordem)

1. O APK novo não foi instalado. O `Updater` só oferece a atualização ao verificar (manual ou após o intervalo) e a instalação exige confirmação do Android. Confirmar com `versionName` = `0.8.0.14` em Configurações → Apps → Wugen, ou com o log `rugen: assets unpacked`.
2. Versão instalada anterior à build 13 (`34a1418`), se o usuário pulou atualizações.
3. Assets: não é a causa provável. O `unpack_bundle` reextrai sempre que o `rugen-assets.id` (SHA-256 do zip) muda.

### Planejamento: torneio igual ao BEYOND JUMP

Ordem sugerida, com o que falta em cada item:

1. **Melhor de N por confronto.** Hoje cada luta vale uma vitória. O BEYOND JUMP usa `wins` (padrão 2). Exige a corrida controlar rounds por confronto.
2. **Força dos personagens na CPU.** Trocar o sorteio 50/50 pela faixa de poder (tier do MenuProto/`cardInfo`). Ler a tier do roster.
3. **Tela de configuração.** Tamanho (2, 4, 8, 16, 32), tipo (SINGLE/TAG/TURNS) e tamanho do time (2 a 4), rounds para vencer, outras lutas QUICK/WATCH. Salvar em `rugen.toml`.
4. **Revelação das outras partidas.** Após a sua luta, mostrar as outras da rodada, com opções assistir o resto, pular ou sair.
5. **Tela da chave.** Chave completa com zoom e posição atual.
6. **Pódio.** 1º, 2º, 3º e 4º.
7. **Modos de equipe (TAG/TURNS).** Seleção de times de 2 a 4 e troca de quem entra. Feito (ver abaixo).
8. **Configuração de cups e chefes.** Equivalente a `tournaments.json`, com chefes (`bosses`) e lista de estágios por cup. Feito (ver abaixo).
9. **Online.** Unificar `online.rs` (chave 8/16) com a nova lógica. Opcional. Feito só no jogo (ver abaixo).

Estado (21/12/2026): itens 1 a 6 feitos (commit local, ainda não publicado na main).

- 1 e 2: `tournament.rs` (`with_wins`, `with_powers`, `cpu_winner`), publicados na 0.8.0.26.
- 3: tela SETUP de `ui/cup.toml` (TORNEIO no título abre ela): 4/8/16/32 lutadores, vitórias por confronto 1 a 5, disputa de 3º lugar, outras partidas ASSISTIR/RÁPIDO. Salva em `[tournament]` do `rugen.toml` (`size`, `wins`, `third_place`, `watch_others`). Tamanho 2 ficou de fora (não é chave); tipo e tamanho de time ficam para o item 7.
- 4: vista ROUND após a decisão do seu confronto: as partidas da rodada, ASSISTIR (a próxima partida da CPU como luta CPU × CPU), PULAR (os dados decidem o resto), SAIR. Com RÁPIDO os dados decidem sozinhos e a vista só mostra os resultados. `Bracket::defer` segura as partidas da CPU até a tela decidir (`cpu_next`, `report_cpu`, `settle_quick`).
- 5: vista BRACKET antes de cada luta sua: o zoom (padrão) mostra o seu pedaço da chave com retratos; VER CHAVE mostra a chave inteira em árvore, coluna por rodada, o seu confronto marcado.
- 6: vista PODIUM no fim (1º a 4º, retratos, a sua colocação).
- Luta assistida não conta nas estatísticas do perfil (`Run::watched`).
- Código: `cupscreen.rs` (dados e botões `cup:*`), `UiKind::Cup`, transições `Cup*` em `game.rs`. Temas: `inkscreens/cup.toml`, `dojoscreens/cup.toml`. Um tema sem `cup.toml` cai no fluxo antigo (sem tela, CPU decidida na hora).
- Prévia sem janela: `RUGEN_CUP_PREVIEW=<pasta> cargo test -p rugen --lib cup_preview -- --ignored` grava PNGs simplificados das vistas.
- Não verificado no aparelho: aparência real (fontes, retratos), toque nos botões, luta assistida.

Correções após o teste no aparelho (22/12/2026):

- "Vitórias por confronto" virou ROUNDS PARA VENCER: cada confronto é uma luta só, com `match_wins` = `[tournament] wins` (`Run::rules`). Antes era melhor de N lutas, e o jogador lutava várias vezes contra o mesmo adversário.
- Chave de 16/32 com poucos lutadores baixados: os que faltam são sorteados do catálogo e baixados como temporários (`temp::Origin::Cup`). O SETUP e a chave avisam. No fim do torneio a tela KEEP pergunta quais manter.
- Retratos de quem ainda não foi baixado: vêm do catálogo (`Catalog::char_item`, `face_path`).
- Zoom: o 3º lugar não cobre mais os botões, e o rótulo do botão estava invertido. Resultado: a linha "CONFRONTO" saiu (mostra só a fase).

Downloads temporários (`temp.rs`, `keepscreen.rs`, `ui/keep.toml`):

- O que é baixado pela seleção (ou para completar um torneio) é temporário e fica listado em `cache/temporary.json`. Só o que vem da página CATÁLOGO, ou é mantido, fica de vez. No catálogo, um temporário aparece como TEMPORÁRIO, com o botão MANTER.
- Ao SAIR, a tela KEEP lista os temporários com MANTER TODOS, MANTER MARCADOS, NÃO MANTER NENHUM e NÃO PERGUNTAR DE NOVO. Se o jogo foi fechado de outro jeito (Android), a pergunta vem na próxima abertura.
- NÃO PERGUNTAR DE NOVO grava `[content] ask_keep = false`: os temporários passam a ser apagados sem perguntar. Para voltar: OPÇÕES › GAMEPLAY › PERGUNTAR SE MANTÉM BAIXADOS.

Item 7, equipes no torneio (22/12/2026, commit local):

- No SETUP: EQUIPES (SINGLE / TAG / TURNS; SIMUL ficou de fora por escolha) e LUTADORES POR TIME (2 a 4), em `[tournament] team` e `team_size`.
- Com equipe, START abre a seleção com a etapa de times (`SelectTeams`; `teams_ok` agora vale também para o torneio). P1 escolhe o time inteiro.
- `start_run` sorteia os outros lutadores em times do mesmo tamanho (`Run::cup_teams`, líder primeiro; a chave usa o id do líder). O que faltar vem do catálogo como temporário, igual ao individual. A força de um time é a soma dos lutadores.
- As lutas (suas e assistidas) saem de `cup_versus`, com `TeamSetup` nos dois lados. A chave e o pódio mostram os nomes do time juntos e o retrato do líder.
- Não verificado no aparelho.

Item 8, cups e chefes (22/12/2026, commit local):

- `crates/app/src/cups.rs` lê o formato do `tournaments.json` do BEYOND JUMP: `id`, `name`, `desc`, `sizes`, `size`, `sim` (`tier`/`random`), `thirdPlace`, `teams`, `wins`, `entrants` (lista ou `"random"`), `onlyListed`, `bosses`, `stages` (ids), `final` (`{"type":"bracket"}` ou `{"type":"boss","boss":"id"}`). Um texto que começa com `@` é chave de idioma.
- Os cups do jogo ficam em `crates/app/src/cups.json`: STAR CUP, COPA RELÂMPAGO (4 ou 8 lutadores, 1 round, só individual, CPU no sorteio) e COPA DOS CHEFES (chefes podem entrar e há chefe depois da final). O jogador pode pôr um `cups.json` na pasta do jogo: um id novo é somado, um id igual substitui o do jogo.
- No SETUP, uma faixa no topo troca o cup (`[tournament] cup`) e aplica os valores dele (tamanho, 3º lugar, rounds, tipos de equipe permitidos).
- Chefes: sem `bosses`, os chefes marcados no select.def ficam fora da chave. O chefe da final é o indicado ou o mais forte da linha do Boss Rush; se estiver só no catálogo, é baixado como temporário.
- Final contra o chefe: vencer a chave abre ENFRENTAR O CHEFE (o seu time contra o chefe sozinho). Se perder, o chefe fica em 1º e você em 2º (escolha do usuário). Vencendo, o pódio mostra CAMPEÃO! O chefe caiu!
- Lutadores listados vêm primeiro (os que não estiverem baixados vêm do catálogo); com `onlyListed`, ninguém mais entra.
- Não verificado no aparelho.

Item 9, online (22/12/2026, commit local):

- O servidor (`play.rugen.dev`, do rugen original, fora deste repositório) sorteia e conduz a chave. Por escolha do usuário, nada mudou nas regras: 8 ou 16 jogadores, rounds da sala, sem 3º lugar, sem equipes, sem cups.
- `Bracket::from_parts` monta a chave do torneio a partir do `TournamentView` da sala (o jogador primeiro, se estiver nela; colocações pelas derrotas; bye mostrado como tal). `online.rs::cup_view` passa isso ao `CupPage` (`p1 = false` para quem só assiste) e `online_data` devolve colunas, zoom e pódio.
- `online.toml` (ink e dojo): as caixas posicionadas, os cabeçalhos e o card do campeão deram lugar às colunas e ao pódio do `cup.toml` (gerados por `genonline.py`, a partir do gerador do cup). Botões: ASSISTIR (luta ao vivo, `bk:watch`), ZOOM (`bk:zoom`) e, no fim, PÓDIO/CHAVE (`bk:podium`). Sem retratos: o servidor não diz o lutador de cada jogador antes da luta.
- Sem disputa de 3º lugar, os dois perdedores da semifinal aparecem como 3º no pódio (offline também).
- 7 chaves de idioma das caixas antigas foram removidas.
- Não verificado no aparelho nem contra o servidor.

Referências no BEYOND JUMP: `external/mods/Tournament/Tournament.lua` (setup, `TM.bracketScreen`, `TM.podiumScreen`, `simulate`), `tournaments.json` e `save/mods/Tournament.json`.

## Mecânicas de luta do BEYOND JUMP (22/12/2026)

Atordoamento, quebra de guarda e Just Defend (commit local):

- `crates/sim/src/stun.rs` segue `dizzy.zss`, `guardbreak.zss` e a checagem de Just Defend de `functions.zss` do Ikemen, com os números do `common.const`. O motor conduz o lutador enquanto ele está tonto ou com a guarda quebrada (`StunPhase`).
- Atordoamento: 1,8 ponto por ponto de dano, nada em hyper; tonto por 1 a 5 s, apertar botões encurta, uma vez por combo.
- Quebra de guarda: 1,5 ponto por ponto de dano do golpe defendido (0,33 em hyper); 1 s aberto.
- Just Defend: defender até 3 ticks depois de segurar para trás. O Ikemen só mostra a mensagem; o bônus (sem dano, sem gastar guarda, metade do tempo preso) é do Wugen.
- Opções em `[game]`: `dizzy`, `guard_break`, `just_defend`, ligadas por padrão. Mensagens em `Match::draw_announce`, pelo `Event::Announce`.
- Online e LAN sempre sem as três: o servidor re-simula as partidas. O replay grava as regras (`SimRules::combat`); um replay antigo toca sem elas.
- `golden_tests.rs`: só os quatro checksums profundos mudaram, porque o `Player` ganhou o campo `stun`.
- Não verificado no aparelho: mensagens na tela, animações e equilíbrio.

Mensagens de luta e assistência no Tag (commit local):

- `crates/app/src/fightmsg.rs` lê o `World` depois de cada passo e não o altera, então vale também online e em replays. Condições de `action.zss`/`functions.zss`: primeiro ataque, contra-ataque, technical, reversal, parry (ReversalDef), perigo (25% da vida), parceiro caiu, troca, elogio de combo (3, 5, 10, 15, 20, 25) e tipo de vitória. "Clutch" é vencer com até 10% da vida: esse número é nosso.
- Até 3 avisos por lado (`Match::call_out`). Opção `[game] fight_messages`.
- Assistência: BAIXO + TAG (TAG sozinho continua trocando). O parceiro entra, dá um golpe e sai; o líder segue no controle. Espera de 400 ticks, como no Stardust Tag. `Teams::assist`, `World::assist_call`, regra `Combat::assist`, opção `[game] assist`. O replay grava a regra. Só offline.
- Golpe da assistência (`World::assist_move`): no BEYOND JUMP ele vem de scripts por personagem, que não temos. Aqui é o primeiro especial (1000 a 2999) que o `[Statedef -1]` do lutador alcança sem gastar barra, ou o último golpe normal em pé.
- Se o líder cai durante a assistência, o parceiro assume. A CPU também chama assistência.
- Correção: em lutas de equipe os IDs vão de 56 em diante, um time após o outro (`World::number_teams`). Os lutadores JUS esperam por esses números na introdução, e antes a luta em equipe não saía dela. O 1x1 mantém 1 e 2.
- Conferido sem tela com 7 lutadores instalados (Arale, GokuSSB, Kohaku, Labrys, Lily, Shiryu, Yuta). Não verificado no aparelho: posição dos avisos (o terceiro pode encostar no contador de combo) e BAIXO + TAG no toque.
- `rugen-formats`: dois testes (`all_reference_*_parse`) falham neste aparelho porque falta `reference/ikemen-go-v1.0.0`; sem a pasta de referência (CI) eles se pulam.

Comandos que os personagens usam e o motor ignorava (22/12/2026, commit local):

- Varredura dos 493 personagens do BEYOND JUMP (`.cns`, `.st`, `.cmd`): nenhum usa `Map`, `MapSet`, `RedLife`, `DizzyPoints`, `GuardPoints` etc. (só Goku e GokuSS trazem `.zss`, que não lemos). O que faltava de fato: `Zoom` (493), `EnvColor` (48), `BindToTarget` (45), `AttackDist` (6). Os quatro estão feitos.
- `crates/sim/src/view.rs`: `Zoom` (fórmula de `system.go` do Ikemen v0.99) e `EnvColor`. Só imagem: fora dos checksums, valem online. `World::view()` dá a câmera a desenhar; `cam_*` continua a da simulação. Desligado em estágios de arena.
- `BindToTarget` e `AttackDist` mudam a luta: regra `Combat::more_ctrls`, ligada offline, gravada no replay, nunca online.
- Conferido sem tela com 7 lutadores: aproxima até 2x na introdução, nos especiais e na vitória, com um lutador na tela quase o tempo todo. Não verificado no aparelho.
- Sobra pouco: `VictoryQuote` (20), `ModifyPlayer` (Ichibei), `SndPan` (GojoShinjuku), `DisplayToClipboard` (só depuração), e linhas com `AnimElem` sem `=`, que são descartadas com aviso (vistas em 5 dos 11 da amostra).

Módulos extras do `add004` (22/12/2026; pedido: os 25 da lista, em lotes; commits locais):

- Motor em `crates/sim/src/arts.rs`; regras em `stun::Combat` (só offline, gravadas no replay por `CombatRules`); estado em `World::arts`, fora dos checksums. Opções na aba MECÂNICAS. Barra de dash em `lifebar.rs::draw_gauge`.
- Lote 1 feito: quebra de combo, Mega Burst (TAG, Single e Turns), choque de golpes, batida na parede e parede quebrada, golpe crítico.
- Lote 2 feito: dash cancel (frente, frente), Roman Cancel (frente + START), Heat Drive (segurar trás + START).
- Lote 3 feito: fúria (Blood Rage, Critical Art e poder cheio depois da virada), zoom dramático, duelo (START na introdução do round decisivo; os dois = morte súbita), parry (segurar B + Z) e fuga de agarrão (B + Z no começo do agarrão).
- Lote 4 (visual) feito em `crates/app/src/fightfx.rs`, só desenho (lê o `World`, nunca escreve; vale online e em replay): zoom de super com fantasmas e cartão do retrato 9000,1, respingos de tinta, contorno e sangue (abaixo de meia vida). Opções na aba VÍDEO, `[video]` em `rugen.toml`. O zoom não age em arena, nem quando o personagem já mexe na câmera ou não usa SuperPause.
- `[video] fight_text` (small, medium, large): nomes, avisos, combo e "WINS". No Android o padrão é small. Os avisos agora são medidos pela tela, não pela largura do cenário.
- Lote 5 (apresentação) feito em `crates/app/src/show.rs`, também só desenho: legendas do narrador, balões de fala, cartões de entrada no round 1, clarão no FIGHT e confete. Opções `narrator`, `speech`, `intro_cards`, `win_fx`, `full_results` e `ranks` em `[video]`. As falas são nossas (`[narrator]` e `[talk]` em `motif/lang`). As vozes do BJ foram dubladas por quem desenvolve o Wugen e podem ser usadas.
- Resultado completo: números dos dois lados (`MatchStats::full_rows`). Rank 0 a 30 e EXP no `profile.json`, só em luta offline do P1; as metas são as do `VP_Win`, a conta do EXP é nossa (o Wugen não tem o score do Ikemen).
- Lote 6 (regras) feito. Motor em `crates/sim/src/perks.rs`, estado em `World::perks` (fora dos checksums), regras novas em `stun::Combat` (`limbs`, `power_break`, `shadow`, `items`, `meta`, `seasons`, `turns_bonus`), só offline e gravadas no replay. Painel e menus em `crates/app/src/perkhud.rs`; neve, pétalas, luz e folhas em `show.rs`. Opções na aba MECÂNICAS.
- Comandos: itens = trás + TAG e frente + TAG; Meta World = baixo + START; sombra = START no começo do especial (estados 1000 a 1499); contra-sombra = Y + B apanhando, até o 4º golpe; habilidade da classe = Y + A.
- Os menus (bônus do Turns, classe e melhoria do Survival) rodam dentro da simulação (`World::menu_step`), com a luta parada, para o replay repetir a escolha.
- Survival RPG: a ficha (`perks::Rpg`) vive em `challenge::Run::rpg`, entra na luta por `RunRules::rpg` e volta dela no fim. Não é salva entre corridas.
- Voz do narrador: `motif/sound/narrator.snd` (o `VP_Commentator.snd` do BJ, dublagem de quem desenvolve o Wugen), embutida no programa; opção `[video] narrator_voice`.
- Escolhas nossas no lote 6: a janela do START para a sombra (8 ticks); perder vida por veneno, mundo ou melhoria nunca mata; o mago acerta um golpe direto em vez dos raios; efeitos e sons são os do jogo.
- Do lote 6 ficaram de fora: usar a ficha do RPG no Single depois de 10 vitórias, os nomes das classes evoluídas (os bônus dos níveis 9 e 19 valem), itens de apoio (support) (as vozes do `VP_FX.snd` entraram depois, ver abaixo).
- Fotos: `RUGEN_HARNESS_PERKS=rpg` (Survival com ficha) ou `1` a `4` (estação). Dois jogos ao mesmo tempo precisam de `--root` diferentes: o cache é o mesmo.
- `ghv.frame` fica ligado até o lutador se recuperar; para contar golpes ou sortear uma vez por golpe, usar `gethit`.
- Escolhas nossas no lote 3: a câmera lenta do zoom dramático tem limite; o duelo não vale no primeiro round; o terceiro parry seguido solta o golpe da quebra de combo.
- Escolhas nossas: no máximo 2 batidas na parede por combo; a quebra de combo pede um toque novo de botão; a CPU usa dados mais raros onde o módulo sorteia a cada tick.
- Partes desses módulos que não foram feitas: Critical Blow, Baroque, Flow Grid, Excel Drive, Rush Chain, Rush Impact, Dramatic Dodge e Counter (Y + C), Dramatic Impact, Declaration of Victory, Dramatic Finish, Super/Dream/Meteor Cancel, Lethal Hit, cores de sangue por personagem, estilhaços, fundos de super, retratos e efeitos próprios (faíscas e sons usam os do jogo).
- Golpe dado por fora da colisão: só vale dentro de `arts_collide` (o motor zera `gethit` no começo da detecção) e com o alvo fora da pausa.
- Fotos sem tela: `Xvfb :97` + `rugen play ... --shot`; lutadores JUS pedem botões na introdução (`--script`).

Os 25 módulos pedidos estão feitos.

Troca com o super dash do Stardust Tag (feita): na troca por TAG, quem tem autor "Stardust Style" e o estado 60 entra direto nele, de trás da borda (`World::tag_dash_in` em `team.rs`). Fica invisível e intocável até cruzar a borda, a câmera não o segue antes disso, e o poder que o estado 60 tira é devolvido. A caixa de golpe é a do próprio personagem (helper 81001): pode errar. Os outros lutadores entram correndo, como no original. Não vale para assistência nem para quem entra no lugar de um caído. Regra `Combat::tag_dash`, opção `[game] tag_dash`, só offline, gravada no replay.

Partida por código (22/12/2026, commit local): ONLINE, CÓDIGO / LAN / IP, JOGAR POR CÓDIGO.

- Dois celulares em redes diferentes, sem servidor: o host gera um código (`WUGEN1-`), o convidado devolve outro (`WUGEN2-`) e os jogos se conectam direto. Só o endereço público é perguntado, ao STUN da Cloudflare. O código contém o IP e metade da chave da partida.
- `crates/net/src/invite.rs`: código e `Tunnel`, que se passa pelo outro jogador em 127.0.0.1. Assim o encontro, o rollback e o envio de arquivos são os da LAN (`lan.rs`, `lanfiles.rs`), sem mudança. `crates/net/src/stream.rs`: envio confiável por UDP para os arquivos. O caminho é o `Direct` de sempre, em modo `patient`.
- `crates/app/src/invite.rs`: a sala (sobrevive à luta; a tela de título fecha) e o aviso no lugar do bloqueio: os dois veem o que o servidor oficial barraria, e PRONTO aceita. Trocar a escolha desfaz o PRONTO.
- Cada lado escolhe o seu lutador e o host também o cenário (ver "Cada um com o seu lutador"). As mecânicas novas continuam desligadas.
- Android: `InviteService` (serviço em primeiro plano, tipo `dataSync`) segura o processo enquanto a pessoa está no mensageiro; `shareText` abre o compartilhar do sistema.
- Conferido: duas cópias no Linux (códigos, lutador de 47 MB enviado, luta, revanche sem código novo) e, em teste, roteador simulado com 8% de perda e atraso de 20 a 45 ms. Não verificado: dois celulares em internets diferentes, e o Java novo só será compilado de verdade na CI.
- Teste instável antigo: `direct_path_that_comes_up_mid_match_takes_over` falha por volta de 1 em 4 vezes neste aparelho, igual em `2b63f1f`.
- Redes que não deixam (NAT simétrico dos dois lados sem IPv6): a tela avisa e sugere Wi-Fi ou ZeroTier. Não há retransmissor.
- Teste com duas cópias: `RUGEN_HARNESS_INVITE=host:PASTA` e `guest:PASTA`, `--open online`, `--root` e `[net] port` diferentes; `RUGEN_HARNESS_ROUND=2` e `RUGEN_HARNESS_REMATCH=1` para a revanche.

Zoom (22/12/2026, commit local), depois do primeiro teste em rede local entre celulares:

- Na LAN e por código a câmera era fixa em `ONLINE_ZOOM` (até 1,25), sem olhar `[camera]`. Agora vale a do host, enviada nas regras (`LanRules::zoom`, protocolo LAN 5). Com um lado mais antigo, ou em servidor, continua a fixa (o servidor refaz a luta com ela).
- Em servidor (23/12/2026): a luta continua com a câmera fixa, mas o desenho não chega mais perto que o `zoom_in` do jogador (`play::pulled_back`, `CameraCfg::view_in`). Só imagem, fora dos checksums; vale também em replay e com host de câmera mais fechada. Efeitos presos à borda da tela no espaço do cenário nascem na borda da câmera da luta, então podem aparecer dentro da imagem. Foto: `RUGEN_HARNESS_NETCAM=1`.
- No Android `zoom_in` passa a 0,7 por padrão (0,85 no computador): a tela comprida mostra a largura do cenário e corta a altura. Quem ainda tem 0,85 no arquivo muda uma vez (`[camera] phone_view`).
- `[video] fighter_zoom` (off, soft, full; padrão soft): limita o `Zoom` do personagem e o do super a 1,12x a câmera na luta e 1,3x em entradas e vitórias. Só desenho.

Cada um com o seu lutador, e universos (22/12/2026, commit local):

- LAN, IP e código: protocolo LAN 6. O convidado entrega o seu lutador na conexão de arquivos (`rugen-put1`, `lanfiles.rs`), que ele mesmo abre; o host confere a impressão digital e joga com ele como P2. As regras do host levam o lutador do host duas vezes: um convidado mais antigo joga com ele. Na sala por código os dois lados mandam a oferta (`invite.rs`, `table`) e PRONTO só aparece com as duas.
- Seleção: coluna de universos (`universe.rs`, `universes.json`, lista do `MenuProto.json` do BEYOND JUMP com ajustes). Fora da lista: OUTROS. Um `universes.json` igual na pasta do jogo soma e vence. Ordem padrão: UNIVERSO. RANDOM sorteia dentro do universo aberto; a busca olha todos e aceita o nome do universo.

Troca de cor no começo da luta (22/12/2026, commit local):

- Os personagens do BEYOND JUMP abrem no 1º round a própria etapa de cor (estado 5903): esquerda e direita trocam a cor, cima e baixo a forma (quem tem), START confirma, baixo + START sorteia. O Wugen já mostrava as setas, mas ignorava `RemapPal`.
- `RemapPal` e `remappal =` (explod, helper, projétil) agora funcionam: `PalMap` em `fx.rs`, regras do Ikemen (paleta que não existe não muda nada; sem `ownpal` vale a da raiz). É só desenho: fora do `checksum`, e os sorteios usados na conta da cor são devolvidos, para dar a mesma luta que uma versão sem isso. Só SFF v2 tem paletas com número.
- P2 começava com `PalNo` 2, fosse quem fosse. Agora cada lutador começa na cor 1 e o repetido na seguinte (`World::first_colours`, `SimRules::colours`, protocolo LAN 7). Replays antigos, servidor oficial e LAN com versão anterior continuam com a 2.
- Quem escolhe a cor na seleção (abaixo) começa a etapa do personagem já nela.

Cor na tela de seleção (22/12/2026, commit local):

- Escolhido o lutador, o cartão dele mostra a pose parada em cada cor com ◀ n / N ▶; CONFIRMAR (ou o lutador de novo) fixa, VOLTAR desfaz. Começa na primeira cor que outra cópia do mesmo lutador não usa. Sem a etapa: quem tem uma cor só, SFF v1, sorteado, lutador ainda em preparo ou por baixar, tutorial e servidor oficial.
- As imagens vêm de `rugen_content::colour_looks` (paletas 1,1 a 1,n seguidas), lidas fora da linha do jogo e guardadas em `cache/colours/`. A etapa é `Colouring` em `roster.rs`; os botões passam por `uiscreen.rs` antes da grade.
- Na luta: `SimRules::picked` (vai no replay) e `World::set_colours`. Nas escadas o P1 guarda a cor (`Run::p1_colours`). LAN e código: protocolo 8, cada lado diz a sua (`LanRules::colour`, 4ª palavra do `rugen-put1`); com um lado mais antigo nenhuma vale.
- Retratos da barra de vida e das cenas usam a cor do lutador, quando o retrato usa a paleta do corpo.
- Corrigido junto: o botão do controle ou teclado sobre um lutador só o mostrava, como o toque. Agora escolhe, também com o 2P.

Retratos LOOPERS e acentos (22/12/2026, commit local):

- Os 7 LOOPERS têm como retrato uma arte de 1280x720 com duas poses, que virava um borrão no quadrinho. `load_image` (`uiscreen.rs`, `bust`) recorta o rosto da primeira pose e reduz para 120x140, só em retratos do preparo e do catálogo.
- A Press Start 2P espreme a maiúscula acentuada ("FêNIX"). `Generator::tall_accents` usa a letra inteira com o acento acima da linha; o `Offset` da fonte devolve as linhas a mais, então nenhum texto muda de lugar. Regerar com `fontgen --roles`.
- As letras 3x5 da luta (`play.rs`, aviso de conexão) não tinham acentos: agora usam `accents.rs`.

Locutor e sons das regras (22/12/2026, commit local):

- `crates/app/src/sfx.rs` diz que som do `VP_FX.snd` do BEYOND JUMP toca com cada regra (`Announce`) e com cada aviso; `motif/sound/fight.rgsnd` tem os 88 usados, em Opus, embutidos no programa. Quem desenvolve o Wugen disse que as vozes são dublagem própria e mandou pôr os efeitos também.
- Refazer o arquivo: `scripts/fight_sounds.py VP_FX.snd saida.snd` (lê as chaves de `sfx.rs`, mono, volume igualado) e `rugen sound-pack saida.snd motif/sound/fight.rgsnd`.
- Abertura: três frases entre o ROUND 1 e o FIGHT do primeiro round; o que não couber não toca. Uma voz por vez (`Cues::busy`), só o combo breaker fala por cima. Narrador e locutor: `[video] narrator_voice`; efeitos: `rule_sounds`.
- De fora: as duas músicas de vitória e o recorde do resultado (o Wugen não tem esses momentos), e os sons dos módulos que não existem aqui.

Preparar para o online (22/12/2026, commit local):

- Regras lidas em rugen.dev (docs `creating/fairness`, `playing/byoc`, `server/packages`, `server/resim`): BLOCKED por uma marca grave, `verify` quebrado ou lista de bloqueio; UNBALANCED com força 1,6x maior, ou vida, ataque ou defesa 2x; pacote de até 150 MB. A luta só é refeita no servidor em caso de discordância, e só se ele for compilado com `resim`. O servidor é aberto: `rugen-dev/rugen-server`.
- Os 7 lutadores da pasta eram bloqueados pelo mesmo comando, uma pausa de 999999 no estado -2 (ligada ao helper 80015, que o código deles não chama).
- `crates/fair/src/fit.rs`: usa os achados da própria análise (`profile::examine`) e muda a luta de verdade: comando que quebra a regra a cada tick é desligado (`triggerall = 0`); número alto baixa e o comando dispara uma vez por estado (pausa 500, golpe 350, dreno 300); vida, ataque e defesa entre 75% e 140% do normal, força entre 80 e 125. Não esconder nada da análise: o servidor pune, e a luta continuaria injusta.
- `crates/content/src/fit.rs`: só os textos alterados ficam guardados, em `online/<id>.<impressão digital da cópia>.json`. O `.rgc` é montado em cerca de 2 s em `cache/online/` quando uma partida, um replay ou um visitante pede (`for_online`, `find_fingerprint`), e apagado ao abrir o jogo e na volta ao título (`drop_copies`). A lista mostra só o original; `matchup.rs` troca pela cópia sozinho. Se o original mudar, a receita deixa de valer e o jogo oferece de novo. Para voltar ao original no online: apagar o `.json`.
- As cópias inteiras da primeira versão (`chars/<id>-online.rgc`) somem da lista e viram receita em segundo plano (`adopt_copies`). O arquivo só é apagado se a receita gerar a mesma impressão digital; se não, fica onde está, escondido, com aviso no log.
- Nome com "(ON)", autor mantido, `online.txt` com a lista do que mudou. `rugen online-copy <char>` faz o mesmo na linha de comando.
- `crates/app/src/fitting.rs`: o aviso na tela do confronto, uma vez por lutador. Quem está na lista de bloqueio oficial não recebe a oferta. Foto: `RUGEN_HARNESS_FIT=<char>` com `--open online`.
- Não verificado: uma luta no servidor oficial com a cópia. Contra o rugen de computador o motor do Wugen pode divergir; os dois se dizem `rugen 0.8.0`.

Counter e Psychic Breaker (22/12/2026, commit local): `answer_step` em `arts.rs`, regra `Combat::counter` (ligada junto com `burst`; replays antigos ficam sem). Quem leva a quebra de combo devolve com um ataque por 600 da barra. Isso só tem resposta se a quebra foi feita com a barra cheia, e custa tudo o que sobrou (esgota). No original a segunda resposta pedia o bônus Asura, de chefe.

Disco: a `target` com testes do projeto inteiro encheu o aparelho. Compilar com `CARGO_INCREMENTAL=0 CARGO_PROFILE_DEV_DEBUG=0`, um pacote por vez.

Editor dos botões da tela e macros (23/12/2026):

- `crates/app/src/touchedit.rs`: tela por cima de qualquer outra (`Shell::touch_edit`), só com toque. Abre em OPÇÕES › CONTROLES e, na pausa, em CONFIG. DE BOTÕES (só com toque ligado). Salva apenas `[touch]`.
- `[touch.places.<nome>]` guarda posição (fração da tela), tamanho e `hidden`; `[[touch.macros]]` guarda os passos (`"forward+s"`). Quem não mexeu fica no lugar padrão. START não se esconde nem entra em macro: ele só pausa. O START das mecânicas é o botão S.
- `touch.rs::Macros`: 3 ticks por passo; o último fica apertado enquanto o dedo estiver; frente e trás seguem o lado do lutador (`Match::faces_right`). Em partidas de rede, macro de mais de um passo não funciona.
- Conferido com toques simulados no Linux (arrastar, criar, salvar, usar na luta). Não verificado no aparelho.

Teste dos 493 lutadores do BEYOND JUMP (23/12/2026):

- `AnimElem >= n`, `<= n` e o mesmo em `TimeMod` são lidos como `= n`, como no Ikemen (`checkEquality`). Antes a condição inteira era descartada, o que afetava 40 lutadores (a Mai subia sem parar no estado 650).
- `TargetBind` / `BindToTarget` convertem a posição entre as escalas dos dois lutadores (tamanho dos lutadores, localcoord). Sem isso o Giorno soltava o adversário atrás dele e o especial não acabava; 398 lutadores usam esses comandos.
- `round.rs::end_stuck_intro`: introdução parada 30 s no mesmo estado termina e a luta começa (a normal mais longa leva 19 s). O Juuzou depende disso com o ajuste de tamanho ligado: espera uma posição exata.
- Sobram defeitos nos arquivos dos lutadores. Estado inexistente: Bo-Bobo, JinMori, Kid, Knuckles, Mario, Neuro, Raffina. CPU parada num golpe: Moria, Super17, Inumaki e, conforme o sorteio, MasterHand.
- GohanBeast, GojoShinjuku, Golbez e VegetaUE passam de 1,4 GB lidos da pasta original; em `.rgc` lutam bem. Converter chega a uns 800 MB.

Tema Beyond (24/12/2026):

- `crates/app/src/beyondgen.rs` (`rugen ui-gen --theme beyond`): o tema Ink com outros fundos, arte e movimento, inspirado no BEYOND JUMP. As telas são as do Ink reescritas por `restyle`; mudou `inkscreens`, gere os dois. Nada foi copiado do jogo original (a colagem de lá usa mangás reais): a colagem é desenhada pelo código e quem atravessa o título é o lutador em destaque do jogador.
- `crates/ui`: `drift` (fundo repetido que anda), `pass` (atravessa a tela), `pulse` (respira) e, na tela, `wipe` (cortina: imagem com um furo, abre na entrada e fecha em `exit_time`). Servem a qualquer tema, inclusive os de jogador.
- Não verificado no aparelho: fluidez do fundo em movimento e da cortina.

## Tela dos modos do DESAFIO (24/12/2026)

- A faixa da corrida (`Lifebar::draw_run_strip`) saiu do rodapé e fica menor, debaixo do relógio (`RUN_STRIP_TOP`): cobria os lutadores e o START.
- `Framing::ground_level`: numa tela mais larga que o cenário, a linha do chão guarda 5 % da altura do cenário abaixo dela. Os cortes `cuthigh / cutlow` do VP_Randragon punham o chão em 147 de 144 em 20:9. É só desenho, a simulação não muda.
- O nome do vencedor entra no lugar do K.O. (`Lifebar::event`), não por cima.
- Em aberto: cenários feitos sem zoom mostram o fim da arte (preto) nos cantos, porque a câmera do celular abre até 0,6.

## Troca de round (24/12/2026)

- `Combat::round_ready` (só offline; gravado no replay, os antigos ficam como eram): a câmera volta ao meio das posições iniciais em cada round e, do segundo em diante, passam 75 ticks entre ROUND n e FIGHT (`READY_TIME`). Online e LAN seguem com os tempos e a câmera de antes: as duas pontas e o servidor simulam igual.
- `Lifebar::draw_shown`: ROUND n e FIGHT aparecem mesmo com `nobardisplay` ligado. Os lutadores do BEYOND JUMP escondem as barras antes da luta, e o anúncio sumia junto.
- `round_fade`: a tela escurece e clareia entre dois rounds. Só desenho.

## Janela que explica cada mecânica (24/12/2026)

- Cada linha da aba MECÂNICAS tem um botão "?" (`has_info`, `info`, `value_x` em `options_data`). Ele abre uma janela com O QUE É, COMO USAR e QUANDO USAR. Fecha com FECHAR, Esc, a seta do toque ou um toque em qualquer lugar. F1 e o START de um controle também abrem.
- Os dados vêm de `settings::mech_data` (`mech`); o estado é `SettingsPage::info`, que guarda o foco para devolver. A janela é `settings_gen::mech_window`, igual nos três temas.
- Textos em `[mech]` dos 11 idiomas: `<id>_what`, `<id>_how`, `<id>_when`. **Mecânica nova na aba precisa dos três textos** (o teste `every_mechanic_is_explained` cobra). Quem mudar um custo ou uma janela de tempo em `arts.rs`/`perks.rs`/`stun.rs` deve corrigir o texto. Kanji novo em `ja.toml`: `fontgen --roles` e `ui-gen` dos três temas.

## O que a ordem dos golpes paga (24/12/2026)

- `crates/sim/src/links.rs`, com os números do `VP_Action.zss`: Chain Limit (10 normais = 1000 de poder, uma vez por combo), Chain Beat e Reverse Beat (200 da barra de dash, espera de 120 ticks), Chain Link (normal, especial e hyper = 1000 de poder), Wild Counter (especial ao sair do golpe ou ao levantar, a menos de 40 de distância: 200 da barra e 60 ticks sem ser atingido) e recuperação (estados 5200 e 5210: 200 da barra). Nada para apertar além do golpe.
- O golpe entra em `World::link_hit`, chamado em `collision.rs` para cada acerto não defendido; `link_step` roda em `arts_step`. O estado é `Art::links`. Força do golpe pelo número do estado: 200, 230, 400, 430, 600 e 630 fraco; +10 médio; +20 forte. **Lutador que numera diferente não ganha Chain Beat.**
- Seis opções em `[game]` e na aba MECÂNICAS, regras em `stun::Combat`, só offline e gravadas no replay. A recuperação não tem aviso próprio: o TECHNICAL das mensagens de luta já aparece.
- `change_state` põe o número do estado um tick antes do `movetype`; quem olhar os dois juntos deve aceitar os dois ticks.
- Sons novos em `fight.rgsnd` (cortados de novo com `scripts/fight_sounds.py`).

## Segundo pacote de mecânicas (24/12/2026)

- `crates/sim/src/rush.rs`, com os números dos módulos do BEYOND onde o arquivo não diz "ours". `World::rush_hit` é chamado em `collision.rs` logo depois de `link_hit` e devolve o dano a mais; `rush_step` roda em `arts_step`; o estado é `Art::rush`.
- **Super Cancel** (uma opção, quatro avisos): poder que cai 500 ou mais num tick, num estado 2000 a 4999 vindo de 1000 a 4999, com o rival ainda apanhando. De especial: Super, ou Meteor com 3000. De hyper: Hyper, ou Dream com 2000. Só avisa; o cancelamento é do lutador.
- **Rush Chain**: acerto com estado anterior 100 a 119, +200 de poder, uma vez por corrida.
- **Lethal Hit**: vida em 50% ou menos, dano dobrado, espera de 180 ticks. Chance de 5% mais 2% por golpe levado no round (o módulo conta o sangue derramado), com no máximo 45% a mais.
- **Baroque** (só Tag): START segurado + TAG num golpe que acertou. Bônus de 0,5% por ponto de vida vermelha (em 1000), no máximo o dobro do dano, nos 5 primeiros golpes, menos hyper e agarrão. A vida vermelha cai 1 por tick; ao acabar, apanhar ou sair, termina.
- **Dramatic Dodge**: Y + C no chão, com até 4 ticks entre os botões. `Hold::Dodge` dura 20 ticks; `arts_absorb` chama `dodged`. Só desvia de NA e SA do corpo. Diferente do módulo: quem desvia volta ao controle (lá o motor escolhe um golpe) e um desvio no vazio espera 30 ticks.
- Cinco opções na aba MECÂNICAS, só offline, gravadas no replay. Sons novos: 7,27 a 7,30, 2,31, 100,17 e 100,34.
- Lutas de CPU simuladas (12000 ticks): Rush Chain 2 a 9 vezes, Baroque 2 (Tag), Dramatic Dodge até 1. Lethal Hit só com vida baixa: 3 a 14 em 9000 ticks. O CPU não faz Super Cancel; há um teste com golpes reais do KFM.

## Break System e Critical Blow (24/12/2026)

- `crates/sim/src/breaks.rs`. `World::break_hit` é chamado em `collision.rs` a cada acerto não defendido; `break_step` roda em `arts_step`; o estado é `Art::breaks` e passa de um round para o outro em `arts_new_round`.
- **Break System**: medidor do tamanho da vida, gasta 1,8 por ponto de dano, hyper não gasta e nada o enche. Vazio: queda, pausa e vida máxima 5%, 10% e 15% menor (`life_max` do lutador, até o fim da partida); o medidor seguinte é 20% maior e cada quebra dá 20% de defesa. Três no máximo. Lutador com `data.dizzypoints` próprio: a proporção é sobre o `data.life` dele, não sobre a vida das opções.
- **Critical Blow**: trás + Z + C no chão, uma vez por round, só com rival de três quebras (sem ele o comando não gasta nada). `Hold::Blow`, estado 1515202000, invencível, sem defesa; tira 24% da vida máxima sem nocautear, fere um braço e uma perna se `limbs` estiver ligado e deixa tonto pela fase `Dizzy` de `stun.rs`.
- Diferente do BEYOND: lá a quebra toma o lugar da tontura do Ikemen e não vale no treino; aqui as duas são separadas e vale no treino.
- Medidor laranja em `Lifebar::draw_breaks`, em cima da barra de dash, com um quadrado por quebra; `perkhud.rs` sobe os textos dos itens quando ele existe. A HUD da arena não o mostra.
- Lutas de CPU (12000 ticks, vida 1000): 3 quebras por luta somando os dois. Três no mesmo lutador é raro em partidas curtas.

**Falta do BEYOND:** personagens de apoio e modos 3D. **Nada dos três pacotes nem do botão "?" foi testado no aparelho.**

## Personagens de apoio (24/12/2026)

- **O que é:** um lutador instalado por lado que entra, dá um golpe e sai. Só Single e Turns, offline, fora das arenas. Opção `[game] support` (ligada), com o "?".
- **Escolha:** na seleção, depois do lutador e da cor (`roster.rs`: `asks_support`, `lock_support`). Segue sem apoio no botão ou na casa "X" da grade (o controle não alcança o botão). O da CPU é sorteado mesmo que o jogador siga sem; o boneco do Treino não tem.
- **Na luta:** `crates/sim/src/support.rs`. Baixo + TAG (reto: na diagonal a tecla é dos itens). Espera de 900 ticks, 30 no Treino; começa vazia e passa de um round para o outro. Fora da chamada o apoio fica `removed`; na tela não conta para KO, tempo, câmera nem como adversário (`is_support`, `assisting`) e não pode ser nocauteado.
- **Guardado em** `TeamSetup::supports`. Com apoio e sem equipe, `teams` é `Some` mas `is_team()` é falso: a luta continua um 1v1. Replays gravam os dois apoios; desafios e torneio guardam o do jogador em `Run::p1_support`.
- **Golpe:** `team.rs::assist_move`. O modo `wide` aceita especiais que começam num estado de preparo e, na falta, o primeiro golpe normal (Goku e Arale usam o 200). Também vale para a assistência do Tag (`assist_wide`; replays antigos sem ele).
- **Teste direto:** `rugen play A B --support1 C --support2 D --training`; em `--script`, `t` é TAG.
- **Falta:** testar no celular (memória com 4 lutadores carregados). Modos 3D não foram pedidos.

## Servidores no celular, app Wugen Server (24/12/2026)

- **Convite:** `rugen://server/<host>` e `rugen://server/<host>/room/<código>` (`link.rs`, `serveraddr.rs::link_host`). Só nome público, sem porta, IP ou usuário, sempre https. A tela mostra o endereço e pergunta; nada é contatado antes do ENTRAR. Sala que sumiu: aviso e lista de salas. Sala com senha: pede só a senha. O Android já entregava qualquer link `rugen:`; nada mudou no Java. Durante uma luta os links são ignorados, como antes.
- **COLAR** em NOVO SERVIDOR (`server_paste`): `serveraddr::find` tira o endereço de uma mensagem inteira. Também vale para texto digitado e Ctrl+V.
- **Conta e endereço novo:** `Profile::online_keys` guarda a chave pública de cada servidor, só depois da assinatura de `/v1/identity` com o nosso nonce (`official::proven_key`); a "key" do `/health` não é usada. Chave conhecida em endereço novo: pergunta antes de usar a conta e, no sim, `move_server` troca o endereço em `profile.json` e `rugen.toml`. Endereço conhecido com outra chave: a conta não é enviada e, se o jogador aceitar o servidor novo, a antiga fica guardada em `key:<chave>`.
- **Limite:** perfil antigo só aprende a chave ao alcançar o servidor no endereço já salvo. Se o túnel mudou antes disso, não há como reconhecê-lo.
- **Mesma conta em dois aparelhos:** `queue_taken` compara o `waiting_secs`. A busca para com aviso e sem `leave_queue`, que tiraria o outro da fila. A tela da busca mostra a conta.
- `crates/proto` e o protocolo não mudaram.

**Medido** (Linux, duas cópias, rugen-server 0.8.0 local com `RUGEN_UDP_BIND=off`): conta criada pelas telas; sala, confronto, luta completa e revanche só por WebSocket, com o mesmo vencedor e o mesmo número de quadros nas duas pontas (2127 e 2097) e resultado aceito pelo servidor. A luta foi KFM contra KFM, vida 1000, 1 round, com escolha, aceite e pedido de revanche automatizados numa cópia descartável do programa. Convites (sala aberta, sumida, com senha e conta nova), troca de endereço com a mesma chave e com outra, e mesma conta em duas cópias: conferidos na tela. Nos convites, o endereço https foi trocado pelo local só para o teste.

**Não verificado em aparelho:** túnel Cloudflare real e HTTPS, abrir o convite pelo Android (jogo aberto e fechado), o botão COLAR com a área de transferência do celular, atraso em rede móvel.

## Versão online do Wugen: `0.8.0-w1` (24/12/2026)

- `rugen_sim::ONLINE_VERSION` vai no `User-Agent` (`crates/net/src/online.rs`) e no relatório de pronto (`matchup.rs::engine`). O servidor só junta versões iguais; `crates/proto` e o servidor não mudaram.
- **Motivo:** a simulação já não é a do rugen 0.8.0. Em 2700 ticks com os mesmos comandos, o KFM ficou igual e os 7 lutadores do catálogo divergiram no tick 1830 (conserto da introdução presa).
- **Quando subir o N:** o teste `online_version_follows_the_simulation` (`golden_tests.rs`) falha se uma partida online passar a simular diferente. Subir o `-w<N>` e só então gravar os valores novos. Precisa do KFM em `reference/` e dos 7 `.rgc` do catálogo em `chars/`; nenhum vai para o git, então no CI o teste passa sem conferir nada. **Rodar aqui antes de enviar mudança em `crates/sim` ou `crates/cns`.**
- **Efeitos:** não joga com o rugen de PC nem com Wugen anterior a isto, e não assiste às partidas deles. O servidor não simula de novo partidas contestadas do Wugen. Contas e ranking seguem iguais. LAN não compara essa versão e continua como era.
- Sala de outra versão: aviso traduzido com as duas versões (`online.other_version`).
- **Medido** (rugen-server 0.8.0 local): duas cópias `w1` entraram na mesma sala e a luta conectou; sala aberta como `0.8.0` recusou o Wugen. A trava acusou os 7 lutadores ao desfazer o conserto da introdução. **Não verificado:** servidor oficial e aparelho.

## Volta à sala e opções de CRIAR SALA (24/12/2026)

- **Saída da sala depois da luta, causa principal** (criada em `1cdc462`): a tela ONLINE salva o servidor novo em `rugen.toml`, mas o `Shell` seguia com a lista antiga. Ao recriar a tela depois da luta, o servidor não estava na lista, não tinha chave provada, contava como desconhecido e a chave da conta não era usada ("no account key"). `Shell::transition` agora copia `Net::take_online` da tela ONLINE. Isso também impede que salvar as OPÇÕES apague um servidor recém-adicionado.
- `RESUME` guarda o `OnlineClient` inteiro: a volta usa a mesma sessão, sem refazer as perguntas de consentimento e identidade. Antes, quem respondia "não" ao envio de lutadores também perdia a sala.
- `Job::RoomPoll`: falha de rede ou página de erro do túnel não tira mais ninguém da sala. O jogo insiste por `ROOM_PATIENCE` (45 s, o mesmo prazo do servidor) com "voltando para a sala"; só sai se o servidor recusar (`room_refused`). Se ele responder "not in this room" na volta da luta, entra de novo uma vez. Falha em REVANCHE ou EXPULSAR (`Job::RoomAsk`) só mostra o aviso.
- **CRIAR SALA:** tocar numa opção criava a sala (`on_press = "form:go"` em todas as linhas), e no celular o OK da caixa do nome também. Agora o toque escolhe (`on_pick`, que passou a valer para um `choice` que é a própria linha), ENTER passa para a próxima opção e só CRIAR cria. No celular a caixa do nome não abre sozinha.
- **PARTIDA RÁPIDA** continua voltando à tela do servidor: o servidor não cria sala para ela. A revanche ali depende da versão própria do servidor.

**Medido** (rugen-server 0.8.0 local, só WebSocket): com 12 s de erro 502 logo depois da luta, a versão nova voltou à sala nas duas pontas, com REVANCHE disponível; a anterior caiu na lista de servidores pela falta da chave. Salas criadas por toque em ink e dojo chegaram ao servidor com as opções escolhidas. Servidor adicionado, ir ao título e voltar: sumia, agora fica. **Não verificado:** celular, túnel real, entrar de novo após "not in this room".

**Plano combinado com o usuário:** 1) isto; 2) ABRIR NO WUGEN e CONVIDAR no app, CRIAR MEU SERVIDOR e remover da lista no jogo; 3) backup, restauração e apagar o servidor; 4) versão própria do rugen-server no app (nome, cor, configurar a sala depois de criada, revanche na partida rápida); 5) histórico no celular do jogador; 6) reconexão automática quando o endereço mudar; 7) torneio com bots. Nada muda no servidor oficial. Cada etapa depende de autorização.

### Etapa 2: na main dos dois repositórios (24/12/2026; `9fd74d8`, Wugen-Server `f20a0bf`)

- **Jogo:** REMOVER SERVIDOR no cartão do servidor (no ar: `hub_remove`; fora do ar: REMOVER ao lado de REPETIR, `hub_remove_off`), com confirmação; o oficial não tem. CRIAR MEU SERVIDOR na barra de baixo, só com controles de toque (`can_host`): abre `wugenserver://open`; se nenhum app atender, oferece o APK do Wugen Server (`HOST_APP_APK`). No toque a dica DEL some.
- **Wugen Server 0.1.4** (`/root/wugen/server`): ABRIR NO WUGEN abre `rugen://server/<host>` só no pacote `io.github.wanderlanlima.wugen`; sem ele, oferece o APK do jogo. COMPARTILHAR virou CONVIDAR (mesmo link, que já abre a página de convite). `wugenserver://` não é BROWSABLE; a tela virou `singleTask`, para não abrir dentro da tarefa do jogo.
- **Verificado:** remover por toque em ink e dojo, diálogo de download, testes, clippy; recursos do app com aapt2 e Kotlin com o compilador do Gradle contra o SDK 23 (só os erros de API antiga que já apareciam antes). **Não verificado:** o APK do servidor completo e a troca entre os dois apps no celular.
- Ordem de envio: Wugen Server primeiro, para o APK baixado pelo jogo já ter o link.
- Etapas 1 e 2 na main; falta o teste no celular.

### Etapa 3: feita em commit local no Wugen Server 0.1.5 (24/12/2026)

- `ServerData.kt` (sem Android, roda no PC) e `DataTasks.kt` (uma tarefa por vez, sobrevive à rotação da tela). Botões FAZER BACKUP, RESTAURAR BACKUP e APAGAR SERVIDOR.
- Backup = ZIP com `rugen.db`, `signing.key` (identidade) e `backup.properties` (nome, mensagem, data). Fora: `packages/`, que é cache.
- **Nunca copiar `rugen.db` direto:** mesmo parado, as contas recentes ficam em `rugen.db-wal`. A cópia é feita por `rugen-server --backup`, com o servidor ligado ou não.
- O rugen-server abre calado um banco de versão mais nova; por isso a restauração compara a versão do esquema e recusa.
- Restaurar confere tudo em `rugen.new` antes de trocar as pastas; se o celular desligar no meio da troca, `recover()` devolve os dados. Restaurar e apagar só com o servidor parado; apagar pede para digitar APAGAR.
- **Verificado com o rugen-server real:** backup com ele ligado, volta das contas e da identidade, 11 arquivos inválidos recusados sem tocar nos dados, troca interrompida, apagar. **Não verificado:** a tela e o seletor de arquivos no celular; o APK completo só compila no GitHub.
- Na main (`fa02b2d`).

### Aviso de revanche (24/12/2026)

- O usuário testou no celular e aprovou: remover servidor, criar sala, lutar, convite por link. Defeito achado: o oponente não sabia do pedido de revanche. O rugen-server só guardava `Member::ready` e não contava a ninguém.
- **Servidor** (Wugen Server 0.1.6, `patches/0002-rematch-asked.patch`): `GET /room/{código}` leva `rematch: [contas]`. É um campo a mais no JSON, fora de `RoomInfo`; `crates/proto` não mudou.
- **Jogo:** `poll_room_asks` lê o campo (`None` em servidor que não o manda), `rematch_wanted` decide. O oponente vê o aviso, ouve um som, tem a linha fixa "X QUER REVANCHE" e o botão ACEITAR; quem pediu vê PEDIDA. Os textos do botão são curtos porque o do anfitrião divide a linha com EXPULSAR (uns 12 caracteres em ink).
- **Medido** com duas cópias do jogo e o servidor alterado: pedido visto em cerca de 1 s, ACEITAR abre a luta nova. Com o servidor sem o patch: sem aviso, a revanche funciona como antes.
- `workers_can_run_at_a_lower_priority` do rugen-server falha neste ambiente (proot não deixa mudar a prioridade); os outros 164 passam.
- Na main (`92fa421`, Wugen-Server `ea48d2c`); o usuário testou no celular e aprovou.

### Opções da sala depois de criada (24/12/2026)

- **Servidor** (Wugen Server 0.1.7, `patches/0003-room-options.patch`): `POST /room/{código}/options`, só para o host, fora de torneio e enquanto ninguém escolhe lutador. Campo ausente fica como está; `password: ""` tira a senha. A luta em andamento guarda as regras com que começou. Mudar as regras apaga os pedidos de revanche, para ninguém aceitar sob regras antigas. `GET /room/{código}` leva `can_edit`; sem ele (oficial e servidores antigos) o jogo não mostra o botão.
- **Jogo:** botão OPÇÕES DA SALA (`room_options`) abre a tela de CRIAR SALA preenchida, com SALVAR e sem FORMATO. `Net::editing` guarda o código da sala e `in_room()` mantém a consulta à sala viva nessa tela (o servidor tira quem some por 45 s). Se alguém entra ou aceita a revanche durante a edição, a escolha de lutadores abre e a edição é descartada. A senha atual aparece como `KEPT_PASSWORD` e não é reenviada se não mudar. Quem não é host recebe o aviso O HOST MUDOU AS OPÇÕES.
- `poll_room_asks` virou `poll_room_extra` (`RoomExtra`: `rematch` e `can_edit`).
- Consertado junto: para espectador, AGUARDANDO UM DESAFIANTE piscava por cima do desafiante (`waiting` olhava `opponent`, que não vem para quem assiste).
- **Medido** com o servidor alterado: opções trocadas por toque em ink e dojo chegaram ao servidor; alguém entrando durante a edição abre a escolha de lutadores; o aviso apareceu para um espectador (mesmo código do oponente). Servidor sem o patch: sem botão. **Não verificado:** celular, e o aviso na tela do oponente depois de uma luta de verdade.
- Já era assim: se o outro desiste durante a escolha de lutadores, essa tela só fecha ao confirmar ou voltar.
- Na main (`935212d`, Wugen-Server `4053e3e`).

### Nome e cor do servidor (24/12/2026)

- O nome já chegava a todos (lista, salas, convite). Faltava a cor.
- **Servidor** (Wugen Server 0.1.8, `patches/0004-server-color.patch`): `RUGEN_COLOR` sai em `/health` como `color`, um **nome** ("green"), nunca um tom. A página de convite usa a mesma lista.
- **Jogo:** `server_color` traduz o nome; nome desconhecido fica sem cor. Vermelho não está na lista: `OFFICIAL_COLOR` é só da linha com o endereço oficial embutido. Faixa na lista, no cartão e ao lado do título nas salas (`here_color`). `rugen-ui` ganhou `color_from` (cor vinda dos dados).
- **App:** oito cores (`ServerColor.kt`), só com o servidor parado, guardadas também no backup (backup antigo mantém a cor atual). **A lista existe em três lugares:** `ServerColor.kt`, `server_color` e `invite.html`.
- **Medido** com três servidores locais em ink e dojo: verde e roxo aparecem, o que pediu "red" fica sem cor. **Não verificado:** a tela do app no celular.
- Numa compilação local o oficial aparece NÃO VERIFICADO: a chave verdadeira só entra pelo `android.yml` (`RUGEN_OFFICIAL_KEY`). Não é defeito.
- Na main (`3522676`, Wugen-Server `bb62790`).

### Revanche na PARTIDA RÁPIDA (24/12/2026)

- **Servidor** (Wugen Server 0.1.9, `patches/0005-room-after-quick-match.patch`): quando a partida rápida **começa** (`try_start`), `room_after` cria uma sala privada com os dois, com o `code` que já vinha em `MatchInfo`. Só se os dois jogos mandaram `room: true` na fila, para um jogo antigo não ficar preso numa sala que não conhece. RANKED não cria sala.
- **Jogo:** a fila responde `rooms: true` (`quick_rooms`); depois da luta o `RESUME` leva o código e a volta é a mesma das salas. `QUICK_ROOM` marca a sala: SAIR volta à tela do servidor, e se o outro sair (ou não houver sala) `leave_quick_room` faz o mesmo, com o aviso SEU OPONENTE SAIU.
- A revanche herda tudo da sala: aviso, ACEITAR, OPÇÕES DA SALA para quem ficou como host, espectadores por código.
- **Medido** com duas cópias do jogo e lutas de verdade: volta à sala, pedido e aceite abrem a segunda luta; um sai e o outro volta à tela do servidor com o aviso; servidor sem o patch segue como antes. **Não verificado:** celular; oponente com jogo antigo em servidor novo (só no teste do servidor).
- Etapa 4 completa, na main (`703c563`, Wugen-Server `87335c2`).

## Histórico de vitórias e derrotas (24/12/2026)

- `crates/app/src/history.rs`: cada luta online jogada vai para `online_history.json`, na pasta do jogo (fora do git). Nenhum servidor lê ou recebe o arquivo; vale para qualquer servidor, inclusive o oficial e os antigos. Quem só assiste não grava nada.
- Guarda as 1000 últimas lutas; as mais velhas ficam só nos totais (`older`). A gravação é inteira ou nenhuma (arquivo `.tmp`), e um arquivo estragado é separado como `.bad`.
- O servidor é reconhecido pela **chave** (`server_key`), então as lutas continuam nele quando o endereço muda. Sem chave, pelo endereço. A mesma luta não entra duas vezes, mas um servidor restaurado de um backup pode repetir números (`SAME_MATCH`).
- Uma luta com relatos diferentes (`disputed`) aparece como NÃO CONTOU e fica fora das contas.
- **Tela:** botão HISTÓRICO no cartão do servidor (também com ele fora do ar). Totais, aproveitamento, sequência, cinco oponentes mais enfrentados e a lista (até 100), com filtro TODOS OS SERVIDORES ou só o escolhido.
- Só conta lutas a partir desta versão. Lutas por CÓDIGO / LAN / IP, sem servidor, não entram.
- Empate não entra (o jogo também não o informa ao servidor).
- **Medido** com duas cópias do jogo e um servidor local: luta até o fim (1-0 / 0-1) e fuga, cada lado com o seu resultado; a tela em ink e dojo com um histórico de exemplo, filtro, volta e servidor fora do ar. **Não verificado:** celular; o tema beyond (gerado do ink) não foi olhado; luta contestada só em teste automático.
- Etapa 5 completa, na main (`094ddb2`).

## Tema Clash (25/12/2026)

Pedido: "eu quero que voce crie uma theme para ele, quero algo moderno, bonito e com efeitos legais, se possível modificar todos os menus e até o UI de combate / interface de batalha."

- `[video] theme = "clash"`, em OPÇÕES › INTERFACE. Duas energias: quente é o P1, frio é o P2, em toda tela. Ink, Dojo e Beyond ficaram como estavam, fora os cartões do seletor de tema: cinco por linha (eram quatro), menores, para o novo caber e a segunda linha não passar por cima da dica.
- **Gerador:** `crates/app/src/clashgen.rs` (`rugen ui-gen --theme clash`). Telas próprias em `clashscreens/` (título, seleção, cenário, VS, resultado, pausa, opções, controles, prática, desafio, equipes, HUD). Online, torneio, catálogo, manter, admin e depurador são as telas do Ink reescritas por `clashskin.rs`: mudou `inkscreens`, gere os três temas. Uma cor nova no Ink precisa de um tom em `TONES` (um teste avisa).
- **Nada é pixel art:** caixas, brilhos e efeitos saem do shader (`fs_shape`, `fs_fx`), e a letra é um campo de distância (`fieldfont.rs`, `fs_sdf`; `Distance` e `Density` no `.def` da fonte). Imagens `x@2x.webp` têm dois texels por unidade.
- **`crates/ui`** ganhou `radius color_to glow light shine blend tint fx sway spin pop once alpha_from scale_from inside` e, na tela, `focus_time radius blades`. Servem a qualquer tema; sem eles nada muda.
- **HUD em tela** (`hud.rs`, `ui/hud.toml`): um tema com esse arquivo desenha ali tudo o que aparece sobre a luta: barras, relógio, anúncios, combo, balões, cartões da introdução, menu online, conexão, ASSISTIR, tutorial, telas do treino e as escolhas da Survival. Vale também na arena. Sem o arquivo, as barras do `fight.def` seguem iguais. `ui/super.toml` é a faixa atrás dos lutadores no super. Para isso, os textos desses avisos saíram das funções de desenho (`online_menu`, `watching`, `link`, `Training::drill`, `perkhud::lines` e `ask`), que os dois caminhos usam.
- **Botões da tela:** `pad.toml` na pasta do tema dá as cores (`touch::Skin`). Posição, tamanho e opacidade continuam sendo do jogador.
- O nome do vencedor espera 54 ticks para o K.O. aparecer inteiro (`KO_STAYS`; só no HUD em tela). Os tempos do `fight.def` são os do Ink, porque as lutas online rodam por eles; um teste compara os quatro temas.
- O HUD em tela também mostra japonês (`fontN.ja` no `fight.def`). Nos outros temas os avisos da luta em japonês saem sem as letras: já era assim.
- **Medido** (Linux, rustc 1.100.1, llvmpipe): `cargo fmt --all --check`, `cargo clippy --workspace --all-targets` (só o aviso antigo de `rgc/sounds.rs` e o de dependências sem uso) e `cargo test --workspace` com saída 0. Ink, Dojo e Beyond comparados com o código anterior em 24 capturas cada (opções, luta, super, K.O., Survival, arena, Tag, treino, lições, editor de botões): iguais, fora o que o código anterior também muda de uma execução para outra (a ponta do rastro da vida num super, o lutador sorteado do título e a contagem de bosses do desafio). Clash visto em 20:9, 16:9 e 4:3, menus e luta, e numa luta LAN entre duas cópias. `cargo check` para `aarch64-linux-android` (std da fonte, C vazio) com saída 0, e os shaders traduzidos para GLSL ES 3.00 e SPIR-V.
- **Não verificado:** celular (fluidez, cores, toque), o clippy da versão 1.97 do CI (aqui só havia a 1.100) e o APK. No título, o fundo animado custa cerca do dobro do Ink em renderização por software; se pesar num aparelho fraco, ESCALA DE RENDER ou o `n` do `fx = "clash"`.

## Reconexão quando o endereço do servidor muda (25/12/2026)

- **Servidor** (Wugen Server 0.1.10, `patches/0006-announce-address.patch`): `rugen-server --announce <https…>` publica o endereço num pacote Pkarr (TXT `_wugen.<chave>`, assinado com a `signing.key`) nos dois relays públicos e sai. `HostSession` chama com o túnel no ar, repete a cada 30 min e, se falhar, a cada 1 min.
- **Jogo:** `rugen_net::beacon` lê os dois relays e fica com o pacote mais novo (um relay demora a ver o que foi publicado no outro). `seek_server` só procura quando um servidor com chave guardada (`online_keys`) não responde, no máximo a cada 30 s.
- `find_server` só aceita um endereço `https` cujo servidor **prove a mesma chave** (nonce). Aí `server_found` troca sem perguntar: conta, nota, consentimento, histórico e lugar na lista ficam. Link recebido continua perguntando (`MovedFrom`).
- Servidores do Wugen Server antigo e o oficial não publicam nada; tudo segue como antes.
- O formato está escrito duas vezes (servidor e jogo); o teste de `beacon.rs` usa um pacote feito por um terceiro programa (OpenSSL). Testes com outros relays: `RUGEN_ANNOUNCE_RELAYS` e `WUGEN_RELAYS`.
- O endereço já não esconde o servidor de quem entrou uma vez: antes, reiniciar deixava essa pessoa de fora até receber outro link.
- **Medido** com Quick Tunnel e relays de verdade: jogo aberto com o servidor desligado, servidor iniciado com outro endereço, achado sozinho 31 s depois do primeiro relay, com conta, chave, nome e consentimento. O `HostSession` rodou aqui na JVM: publica ao ficar ONLINE e não deixa processo ao parar. **Não verificado:** celular (rede móvel, tela apagada), a repetição de 30 min, vários servidores perdidos ao mesmo tempo.
- Etapa 6 completa.

## Torneio completado com bots (25/12/2026)

- **Criar sala:** com formato BRACKET, num servidor que diz `bots: true` em `/health` (só os do Wugen Server), a linha ESPECTADORES vira BOTS: OFF, FÁCIL, NORMAL, DIFÍCIL (o bracket já tem suas próprias vagas para assistir). Nível da IA: 2, 4 ou 6 e mais 1 por fase, até 8.
- **Servidor** (0.1.11, `patches/0007-bracket-bots.patch`): no sorteio, os bots (`BOT_ID + n`, seeds abaixo de todos) ocupam as vagas. Só se todos os inscritos entraram com `bots: true`; um jogo antigo na sala volta tudo para byes. Continua exigindo 2 pessoas. Bot contra bot é sorteado na hora (55% para o seed maior). `next()` só chama pessoa contra pessoa.
- `GET /room/{código}` leva `bots: {level, ready, seed, fights}`; `POST /room/{código}/bot` diz que a luta começou (sem `won`) ou acabou (`won`, `score`). `crates/proto` não mudou.
- **Jogo:** `botfight.rs`. LUTAR COM O BOT abre a seleção; a luta é offline, com as regras da sala, contra um lutador instalado aqui (o mesmo para o mesmo bot durante o torneio). Uma thread avisa o começo, consulta a sala a cada 10 s e manda o resultado. Qualquer saída (desistir, título, fechar) é derrota. Não entra em perfil, nota nem HISTÓRICO. Empate é do jogador.
- **Prazos:** 5 min para começar, 30 min para acabar, 2 min sem sinal durante a luta (na sala continuam 45 s).
- O servidor confia no resultado que o celular manda. Os outros não assistem à luta contra bot.
- **Medido** com um jogo de verdade no Clash e o segundo jogador por script: sorteio, lutas ao mesmo tempo, fim por tempo, desistência pela pausa e volta à sala. Telas vistas em Clash, Dojo e Ink. **Não verificado:** celular, dois jogos de verdade até a final, modo ARENA e bracket de 16 no jogo.
- Etapa 7 completa: era a última do plano do Wugen Server.
- O tema principal agora é o **Strike** (26/12/2026; antes era o Clash): desenhe e confira telas novas nele primeiro. É também o padrão de `[video] theme`, só em instalações novas: o `rugen.toml` guarda o tema desde a primeira abertura, então quem já tinha o jogo continua no que está gravado (até o ink que nunca escolheu).
- **Botão de voltar no toque:** nas páginas online ele muda de lugar para não cobrir nada (`OnlineScreen::touch_menu`, `touch::corner`): SALAS (à esquerda de CRIAR SALA), bracket (antes do aviso da fase) e confronto (rodapé). Um teste confere contra os botões de Ink e Dojo; mudou o cabeçalho de uma página, confira ali.
- **Transparência dos botões no editor (`touchedit.rs`):** `-` e `+` na primeira linha mudam `touch.opacity` (nada selecionado: todos, apagando os valores próprios) ou só a do controle selecionado (`opacity` em `[touch.places.*]` e `[[touch.macros]]`, opcional). O editor mostra a opacidade real; a seleção é uma moldura de cantos. Nos temas com aparência própria, `touch::solid` faz cada passo até 100% aparecer (antes parava em 67%).
- **Toques que sobram da luta (`AfterFight` em `online.rs`):** voltando de uma luta, a página da sala vazia só tem SAIR; quem ainda apertava golpe saía, e se fosse o dono a sala ou o torneio fechava para todos. Agora confirmar, B e toques não valem até a sala carregar e passarem 30 ticks sem apertar (no máximo 600). Esc e o voltar da tela valem sempre. No confronto, o foco começa em MUDAR LUTADOR e SAIR só aceita confirmar depois de o jogador ir até ele.

## Regras da luta escolhidas pelo dono do servidor (25/12/2026)

- **App** (Wugen Server 0.1.12, `patches/0008-fight-rules.patch`): tela "Regras da luta" com Oficiais, Do offline e Personalizadas (lista de ligar e desligar). Vai para o servidor em `RUGEN_FIGHT_RULES`, muda só com ele parado e entra no backup.
- **Servidor:** `/health` leva `fight_rules` (nada, nas regras oficiais). Sala e fila recusam com 409 o jogo que não manda `fight_rules: true`. `crates/proto` não mudou.
- **Jogo:** `fightrules.rs` tem os nomes, os de `CombatRules`. Ficam de fora os de Tag, Turns e Survival (assist, apoio, tag dash, baroque, turns). O confronto pergunta as regras uma vez antes do pronto e as põe no `engine` declarado (`rugen 0.8.0-w1 rules:a+b`): o servidor só começa a luta com os dois iguais, e quem assiste e os replays leem dali. Regra que o jogo não conhece: aviso para atualizar.
- Mecânica nova online: nome em `MECHANICS` (jogo) e em `FightRule` (app). Mudou o que uma mecânica faz: suba o `-wN` de `ONLINE_VERSION`, mesmo que o teste das regras oficiais passe, porque ele não as liga.
- A luta contra bot do bracket usa as mesmas regras (antes usava as opções de cada jogador).
- Ao entrar (salas, sala ou fila), um aviso lista as mecânicas, uma vez por abertura do jogo; a página do servidor e a sala dizem quantas são.
- **Medido:** com as 36 ligadas, a simulação corrigida a cada 7 quadros termina igual à direta (`every_mechanic_survives_a_rollback`). Três jogos de verdade no Linux, um atrás de 60 a 110 ms por sentido: luta até o fim, mesmo vencedor e 1852 quadros nos dois, aceita pelo servidor, com um espectador. Telas vistas no Clash. **Não verificado:** celular, o app compilado (só o CI compila), lutador diferente do KFM nas lutas online, bracket com estas regras, celular com jogo antigo na tela.
- O equilíbrio (JUSTO, DESEQUILIBRADO, BLOQUEADO) não mudou. **Etapa 2, sem aprovação ainda:** opção de permitir lutas desequilibradas.

## Fim da luta numa sala: REVANCHE, TROCAR DE LUTADOR, SAIR DA LUTA (25/12/2026)

- **Defeito relatado:** depois da luta os jogadores saíam e a sala fechava. A volta caía direto na página da sala, onde o voltar do celular, Esc ou SAIR tiravam da sala na hora (e a do dono fecha para todos). Não há prova de que foi essa a causa no celular dele; nos testes com dois jogos a sala não se fecha sozinha.
- **Agora:** `After` em `online.rs` é um quadro por cima da sala, com o placar (`fight_over`, chamado pelo `game.rs`). A sala segue sendo consultada por baixo. Vale também para a sala depois da PARTIDA RÁPIDA; não para bracket, ranked nem espectador.
- `Again::Same` (REVANCHE) escolhe o mesmo lutador e confirma sozinho **só** se os dois trouxeram o mesmo da última luta (`LAST_SET`, impressões digitais). Se o outro trocou, quem pediu revanche espera na tela do confronto e confirma vendo o novo lutador. `Again::Change` abre a seleção. A luta começa quando os dois escolheram.
- SAIR DA LUTA (e Esc / voltar) fecha o quadro e fica na sala; se já tinha pedido, desiste (`on: false`, Wugen Server 0.1.13, `patches/0009-rematch-taken-back.patch`; em servidor sem isso o pedido continua valendo).
- `AfterFight` conta também os direcionais e pede 45 ticks sem apertar.
- Sair da sala sempre pergunta antes. O voltar não vale enquanto `AfterFight` segura os toques que sobram (no máximo 10 s).

## Tema Strike (25/12/2026)

Pedido: o Rift ficou quase igual ao Clash (só o título era outro; a seleção tinha 72% dos elementos na mesma posição e tamanho). O dono quis um tema novo no jeito do vídeo do SHONENBREAK CRUSADERS (XxayPixX), sem mexer em Clash nem em Rift. O Strike segue a organização de lá (lutador gigante de um lado, cartões com nome do outro, uma fileira por universo); logo, arte, ícones e textos dele não entraram aqui.

- `[video] theme = "strike"`. É o padrão desde 26/12/2026.
- **Gerador:** `strikegen.rs`, telas em `strikescreens/`, efeito `fx = "strike"` no shader (tipo 9). Páginas online, torneio, manter e depurador são as do Ink recoloridas, com o fundo e a letra do Strike.
- **Seleção em prateleiras (refeita em 25/12):** o dono pediu a seleção o mais perto possível do vídeo e feita para o toque. Cada universo é uma fileira que desliza de lado sozinha, e as fileiras rolam para cima e para baixo, sem páginas nem abas.
  - **UI (`crates/ui`):** `glide` em `list` / `hbox` com `items` e `cell_h` / `cell_w`: segue o dedo (`grab`, `pull`, `release`), continua com o impulso e para num cartão inteiro; só monta o que está perto da vista; o que sai pela borda esmaece. `bar_of` é a barra (arrasta ou toca), `slides = "rail:3"` a seta da fileira, `arrive` com `pop` é a entrada quando o valor muda.
  - **Toque:** `Gesture::down(true)` quando há um `glide` sob o dedo (`Ui::glides_at`); aí saem `Grab` / `Pull` / `Release` no lugar de `Hover` / `Wheel`, então arrastar não marca lutador. As outras telas seguem como antes.
  - **Dados:** `Roster::shelve` monta `rows[]` e `place`; `slot_at` traduz `rows[2].rail[4]` para a posição do elenco. Sem universo, por nome, autor, recentes ou busca: fileiras que cabem na tela.
  - **Tocar no lutador marcado confirma** (`shelved` em `uiscreen.rs`). Nos outros temas o toque continua só mostrando.
  - **Corpo inteiro:** `rugen_content::standing_look` grava `cache/colours/<lutador>/stand.png` fora da thread do jogo, 8 ticks depois de o cursor parar nele. Sem esse sprite, fica o retrato.
- **Universo sozinho:** tocar no nome ao lado da fileira mostra só aquele universo (`universe:<n>`); de novo, ou no botão com X, volta tudo.
- **Variantes (`variants.rs`, `variants.json`):** formas do mesmo lutador dividem um cartão com "×N". A lista pronta usa os ids de `universes.json`; id formado por outro id mais nome de forma (`SSJ`, `Boss`, número...) entra sozinho, no mesmo universo. O que o jogador separa ou agrupa vai para `variants.json` na pasta do jogo e vale por cima. Só nas prateleiras e com um cursor (`Roster::stacks`): com dois jogadores cada forma tem o próprio cartão. A busca também junta (27/12/2026), e o cartão mostra a forma achada. No MODO VS contra a CPU, `set_cpu` refaz os cartões: até o build 109 eles ficavam separados quando cabiam 5 por fileira (o valor inicial). Ainda não há lista de variantes no catálogo.
- **Música nos menus (`jukebox.rs`, `playlist.json`):** as músicas de `music/` tocam em sequência em todos os menus, sem contar as lutas, e continuam de onde pararam ao voltar de uma. O player fica no rodapé da tela inicial do Strike (`player` em `title.toml`, ligado a `UiScreen::player`); um tema sem esse nó não toca nada, porque não teria como parar. Volume e mudo são só dos menus, por cima do volume de música das OPÇÕES. Quem tem `title.mp3` continua ouvindo ela até usar o player. `Audio::track` diz onde a música está.
- **Interface:** `on_drag` em um nó dentro de um item de lista `glide` é a alça que carrega o item (`{from}`, `{to}`; `when = "carried"` aparece no item segurado), por dedo ou mouse. Um `slider` com `glide` segue o dedo.
- **Prateleiras fora da seleção (`shelves.rs`):** o CATÁLOGO do Strike (`strikescreens/catalog.toml`) e o Modo Adm (LUTADORES e os lutadores de um evento) usam a mesma organização: uma prateleira por universo, ordem do painel, variantes no mesmo cartão, toque no nome para ver um universo sozinho. Os dados são `shelves` (lutadores) e `rows` (cenários, músicas e o que a busca acha). O cartão marcado mostra as formas ao lado (`cat:form:`, `adm:form:`); com MARCAR VÁRIOS, tocar em um cartão marca todas as formas dele (`adm:deck:`). O catálogo dos outros temas continua em páginas de cartões (`Page::cols` fica em 0).
- **Ajudante:** não pode ser o lutador já escolhido nem outra forma dele (`Roster::taken`), nem no sorteio, nem o da CPU. Vale em todos os temas; no Strike a etapa fica dourada e o cursor sai do lutador escolhido. Em português o apoio agora se chama AJUDANTE.
- **Quem está em destaque:** `lead1`, `lead2`, `pair`, `beside1`, `beside2` nos dados da seleção.
- **UI:** texto com `angle` de 90 graus dentro de lista agora é recortado no sentido certo.
- **Teste:** `the_screens_are_laid_out_their_own_way` compara as caixas com Clash e Rift.
- **Falta ver:** no celular; páginas online com servidor.

## Torneio: continuar depois e configuração em etapas (25/12/2026)

- **Salvar:** `cupsave.rs` grava `cup_save.json` na pasta do jogo (escrito ao lado e trocado) no sorteio, depois de cada luta e a cada passo da tela. Guarda configuração, times, chave com a semente, apoio, cores, cenários e chefe, tudo por id. Some quando o torneio acaba. Uma luta interrompida recomeça do início.
- **Continuar:** com um torneio salvo, TORNEIO abre CONTINUAR / NOVO TORNEIO (`CupResume` → `resume_cup`). Lutador que sumiu do aparelho e do catálogo é trocado por outro daqui; se for o do jogador, o salvo é descartado. A tela MANTER não oferece apagar quem ainda está no torneio salvo. SAIR virou SALVAR E SAIR.
- **Etapas do SETUP** (`cupscreen::Step`): FORMATO, REGRAS, PARTICIPANTES, CHAVE. Chaves novas em `[tournament]`: `final_wins` (0: igual), `round_time` (-1: opções, 0: sem limite), `ai` (0: opções), `stage`, `bosses` (ausente: o do cup), `entrants`, `seeded`. As antigas continuam valendo.
- **Chave:** `Bracket::with_seeding` separa os mais fortes; no sorteio livre, SORTEAR DE NOVO (`CupRedraw`) aparece até a primeira luta.
- **Telas:** `inkscreens/cup.toml` e `dojoscreens/cup.toml`; mudou uma, gere os cinco temas. `ROSTER_PAGE` precisa bater com a grade `roster` (há teste).
- **Falta ver:** no celular; torneio salvo com lutadores ainda baixando do catálogo.
- **Modo Adm** (busca do catálogo): sempre na tela do Strike (`strikescreens/admin.toml`, `OWNER_THEME` em `game.rs`), seja qual for o tema. Os `admin.toml` dos outros temas ficaram sem uso. As páginas foram reorganizadas em 28/12/2026: ver "Modo Adm em cinco áreas", no fim deste arquivo; onde esta lista diz "aba", leia a página de mesmo nome.
  - `panel.rs`: o painel publicado (`painel.json` no release `conteudo`, assinado Ed25519). Nome, autor, universo, escondido, manutenção, chefe, novidade, destaque, ordem e variantes. O jogo só aceita chaves de `owner.keys` (uma pública por linha) ou a do próprio aparelho, e recusa um `serial` menor. `owner.keys` tem o código do aparelho do dono, conferido por ele em 26/12/2026.
  - `owner.rs`: no aparelho do dono, chave que assina, rascunho, registro, cópias (`admin-copias/`) e PIN. Trocar de celular pede um código novo e um APK novo. O dono faz isso sozinho, sem depender de ninguém: os passos e os botões (arquivo `owner.keys` no GitHub, andamento, APK) estão em SEGURANÇA > OUTRO APARELHO; um aparelho fora de `owner.keys` não consegue publicar (`panel::refused`). A lista de personagens é buscada de novo ao abrir o catálogo ou a seleção (`Catalog::renew`, se passou de 60 s) e quando a conversão de um envio termina (`Admin::look`, a cada 20 s).
  - `admin.rs`: apagar ou trocar um arquivo renomeia o antigo para `.lixo` (LIXEIRA); o conversor ignora `.lixo` e `painel.json`.
  - Sem resposta do GitHub, a página diz o motivo (`net::trouble`: nome, tempo, certificado, corte) e a chave digitada fica no campo para tentar de novo.
  - ENVIAR > PROCURAR AQUI mostra as pastas do celular dentro do jogo (`storageRoots` no `RugenActivity`), porque há aparelhos sem seletor de pastas. Precisa do acesso aos arquivos. Falhas de envio ficam no REGISTRO.
  - Teste sem GitHub: `WUGEN_ADMIN_API`, `WUGEN_CATALOG`, `WUGEN_PANEL` e `--open admin`.
  - **Eventos e avisos** (`events.rs`, aba EVENTOS): aviso, evento com datas e lutador da semana dentro do painel assinado. Os dias viram à meia-noite de Brasília, pelo relógio do jogador. Título do Strike: faixa (`event` em `title.toml`) e janela; o lutador da semana fica sozinho no destaque, e um que ainda não foi baixado leva ao catálogo. Seleção do Strike: selo EVENTO. Os outros temas só mostram o lutador da semana no lugar do destaque. Um jogo de build 102 ou mais antiga ignora os eventos, e o Modo Adm dela os apagaria ao publicar.
  - **Controle do jogo** (`control.rs`, aba CONTROLE): modos do menu em breve ou escondidos (`MODES`; Opções e Catálogo nunca), online em manutenção com recado, e build mínimo que só avisa ou trava o online. `UiScreen::action` barra a entrada a partir dos menus e `Game::follow` a dos links; quem já está em uma luta ou sala não é tirado. O build é o quarto número da versão do APK (`WUGEN_BUILD` nos testes). No Strike o motivo aparece na janela do título; nos outros temas, na descrição do item e em um aviso do Android.
  - Para testar uma publicação sem a chave do dono: um jogo de teste com uma chave inventada em `owner.keys` (nunca no commit).
  - **Balanceamento** (`tune.rs`, LUTADORES > BALANCEAR): vida, dano, defesa e barra de 50% a 200% por lutador. Vale nas lutas deste aparelho; online e LAN não, porque o servidor refaz a luta a partir das entradas e não conhece o painel (as salas têm limites próprios, `fightrules.rs`). A gravação leva os valores em `SimRules::tuned`, por posição em `World::data`.
  - **Saúde do jogo** (aba SAÚDE): conversor, recusados, sem universo, sem imagem, nomes repetidos, lutadores com erro neste aparelho, tamanho, lugares usados no release e downloads (contados só quando o dono pede).
  - `panel::dir_id` reconhece o lutador pela pasta, também a cópia de um zip (`cache/rgc/chars/<id>-<hash>.rgc`).
  - **Envio de arquivos** (`outbox.rs`, aba ENVIAR): a fila fica em `admin-fila.json` na pasta particular e continua quando o Modo Adm é aberto de novo. O GitHub não aceita meio arquivo: o que estava indo recomeça, e o que já chegou é reconhecido pelo SHA-256 (`digest` do asset) e não vai outra vez. Erro de rede e limite de chamadas esperam e tentam sozinhos (`after`); chave recusada para a fila até CONTINUAR. A lista dos releases é lida uma vez por rodada, não duas por arquivo, e o conversor é chamado uma vez, no fim ou na pausa. O registro ganha uma linha por rodada (antes, uma por arquivo empurrava para fora as publicações: ele guarda 60).
  - **Destino:** `plan`/`places` escolhem o release de cada arquivo antes do envio. São 1000 por release, contando `.lixo`; 10 lugares do `conteudo` ficam para o painel e as listas. CRIAR OUTRO faz `conteudo-<n>`. A tela mostra também o `catalogo` (o que o conversor produz) e os releases que o jogo não lê.
  - **Android:** `InviteService` segura o jogo também durante o envio, com aviso do andamento (Android 13 ou mais novo pede a permissão no primeiro envio) e trava de energia. SAÚDE mostra como o Android diz que o jogo fechou (`endings`, Android 11 ou mais novo; `WUGEN_ENDINGS` nos testes).
  - **Release cheio:** o próximo é criado sozinho, dos dois lados. Envio: `conteudo-<n>` (`Admin::make_home`), quando nenhum tem lugar; se o dono escolheu um e ele encheu, o resto vai para os numerados. Conversor: `catalogo-<n>` (`outputs`, `spread` e `publish` em `catalog.py`), com 990 arquivos em cada. O nome do segundo não pode começar com `conteudo`, senão o conversor leria o que ele mesmo fez. `catalog.json` fica sempre no `catalogo`, e o jogo segue o endereço de cada item: não exige APK novo.
  - **Nome repetido (27/12/2026):** enviar um arquivo cujo nome (ou id) já está no jogo, usar TROCAR ou trazer da lixeira algo que tem outro no lugar pergunta antes: NOVA VARIANTE (nos que não são lutadores, MANTER OS DOIS) ou TROCAR O ANTIGO (`Clash`, `Page::old`, `Page::parcels`). Até o build 108 a troca era direta. A variante sobe como `<nome>-<n>` (`admin::beside`) e entra no universo do antigo; da lixeira ela só muda de nome, sem reenviar (`Cmd::Beside`). No conversor, `form_id` dá a ela o id do outro com o número, seja qual for a pasta de dentro, e é isso que a põe no mesmo cartão. O mesmo arquivo com outro nome não sobe de novo.
  - **Imagem do cartão (`cardart.rs`, botão IMAGEM em LUTADORES):** o dono escolhe uma foto, enquadra (APROXIMAR, LADO, ALTURA) e ela vira `cartao-<sha16>.webp` (540x720), enviado ao catálogo na hora de PUBLICAR, antes da assinatura; o painel guarda sha256 e tag em `Fighter.art`. O jogo baixa, confere o sha256 e guarda três tamanhos em `cache/cartoes/`; `panel::dress` troca o retrato no manifesto. Vale na seleção, no VS, no resultado, na tela inicial, no catálogo e no online. As fotos da barra de vida continuam vindo dos sprites. O conversor ignora `.webp`. Teste sem celular: `WUGEN_ADMIN_PICTURE`. No Android: `RugenActivity.pickPicture`.
  - **Retrato com fundo próprio (`cardart::fills`):** dado `plate` (tem fundo, o Strike desenha inclinado com moldura) ou `cutout` (recortado, como sempre foi). Só as telas do Strike usam. `crop = "x y w h"` em um nó de imagem recorta antes do `fit`. Um nó com `skew` não pode ficar dentro de um painel com `cut`: o corte desenha em tiras e cada uma inclina sozinha.
  - **Vitrine da tela inicial (`showcase.rs`, `reel.rs`, `crates/video`):** `Event` do tipo `Show` no painel, com `show {media, tags, label, pinned, youtube}`. Os arquivos ficam só no release `vitrine` (criado na primeira publicação ou em ENVIAR > DESTINO), que o conversor e o envio de personagens ignoram.
    - Vídeo em arquivo: MP4 em H.264 cortado e reduzido no aparelho do dono (`rugen_video::shrink`, OpenH264, até 960x540, 30 fps, 180 s, sem som) para o formato próprio `.wgv`; toca dentro do jogo em `mem:reel`. HEVC e 10 bits são recusados com aviso.
    - Link do YouTube: a capa vira o banner e, no Android, `RugenActivity.playVideo` põe o player oficial por cima do nó `showcase`. A página avisa pelo título (`on`, `over`, `no`) e `nativeFilm` repassa: o vídeo fica até o fim, e sozinho recomeça. Sem controle sobre anúncio. Fora do Android fica o banner com ASSISTIR.
    - Turnos em `UiScreen::take_turns`: vitrine, três lutadores em destaque, vitrine. Com uma fixada, só ela, outras fixadas e as de etiqueta NOVO PERSONAGEM.
    - Só o Strike tem o nó `showcase`. Builds até a 111 ignoram a vitrine, e o Modo Adm delas a apagaria ao publicar.
    - Teste sem celular: `WUGEN_ADMIN_VIDEO`, `WUGEN_ADMIN_PICTURE`, `WUGEN_YTIMG`.
  - As seis partes combinadas do Modo Adm estão feitas. Em aberto: balanceamento no online (precisa do Wugen Server) e trava por digital.

## Tema Rift (25/12/2026)

Pedido: recriar para o jogo, adaptado para mobile, a direção visual de um screenpack mostrado em vídeo (SHONENBREAK CRUSADERS, de XxayPixX). Decisão: tema original na mesma direção (fundo quase preto, carmim, azul, letras pesadas inclinadas); nada do pacote dele (logo, arte, ícones, telas) entrou aqui.

- `[video] theme = "rift"`.
- **Gerador:** `crates/app/src/riftgen.rs`, telas em `riftscreens/`. Usa o kit de desenho do `clashgen.rs` e o `clashskin.rs`; `recolour` troca as cores, os cantos e o foco nas páginas online, torneio, catálogo, manter, admin e depurador.
- **Toque:** título em blocos de 112 unidades, abas e linhas das opções com 56, pausa com 50, células da seleção com 78 (8 x 5 por página). A página da seleção agora sai do nó `grid` da tela (`Ui::page_cells`, `Roster::page`); antes eram sempre 60 células.
- **Efeito novo** `fx = "rift"` em `shader.wgsl`, sem ruído.
- **Não verificado:** celular (fluidez, cores, toque). As páginas online foram vistas só sem conexão.

## Ficha do lutador igual à do servidor (26/12/2026)

- **Defeito (desde `92cb463`):** o servidor (rugen-fair 0.8.0) recusa `AnimElem >= n`, `<= n` e `TimeMod` sem `=`, e ignora o controlador inteiro; o jogo os lê. A ficha saía diferente e o servidor recusava o confronto ("profile does not match its files"). Cinco dos 493: Akame, Denji, Golbez, Itadori e Tohno.
- **Correção:** `Dialect::Servers` em `rugen-cns` (`parse_states_as`), usado só em `profile::analyze_texts`. A luta não muda.
- **Fichas guardadas:** `PROFILE_RULES` em `rugen-content` (`profile_rules` no `rugen.json`) faz refazer as antigas. Mudou a conta da ficha: suba esse número, não `FAIR_VERSION`, que o servidor compara.
- **Medido:** os 493 comparados com a análise do servidor (só os textos, constantes padrão): 492 sempre iguais. **Pucci** varia sozinho: tem dois `custom_state_kill` e a análise cita um deles ao acaso (`HashMap`), no jogo e no servidor. O original já é bloqueado e não é enviado. **Não verificado:** celular.

## Análise dos golpes e PREPARAR CÓPIA corrigidos (25/12/2026)

- **Defeito:** a análise dos servidores lê o primeiro número do texto. `cond(numhelper(1520), 14, 12)` contava como 1520, e a cópia gravava 350 no lugar de 14. 18 lutadores do BEYOND saíam mais fortes (Thor, Jotaro, Kaido, Toji...).
- **Duas leituras** (`Reading` em `profile.rs`): `Servers` é a de antes e continua decidindo o que o jogo mostra e declara, porque o servidor oficial usa a mesma. `Exact` (`peak.rs`, `analyze_exact`) segue todos os ramos da expressão e dá o maior dano possível. O balanceamento deve usar a `Exact`.
- **Cópia:** baixa só o ramo que passa de 350, inclusive na defesa e em projéteis. O texto fica `cond(14, <original>, 14)`: o número da frente é o máximo verdadeiro, para o servidor ler certo. `LifeSet` no adversário vira perda de 300, uma vez.
- Cópias antigas (`rules` em `Recipe`) deixam de ser usadas; o jogo oferece fazer de novo.
- **Parada do tempo do BEYOND** (helper 80015): dura no máximo 700 ticks e gasta barra. A leitura exata só avisa. Na cópia para o oficial ela continua desligada, porque ele a proíbe.
- **Medido:** nos 493, nenhuma cópia bloqueada em nenhuma das leituras, nenhum golpe acima do original e nenhum de até 350 alterado; 191 de 26212 golpes dependem de variável e não têm máximo conhecido. **Não verificado:** luta de verdade com as cópias, o app inteiro compilado.

## Modo Equilibrado: protótipo e medições (25/12/2026)

Objetivo: o sistema de balanceamento, para qualquer lutador. Os originais nunca mudam; as cópias dos testes são temporárias.

- **Cópia** (`crates/fair/src/balance.rs`, `balance::plan`): até 250 de dano nada muda; acima desce em curva até 350 (golpe de graça) ou 450 (barra cheia).
- HitDef rearmado a cada quadro: sozinho no estado, `cond(MoveContact, 0, N)` (a cena do Yugi exige `MoveHit = 1`); com outros, `persistent = 0`.
- Vida tirada sem golpe (`drains`): segue as cenas por ChangeState, corta só o que passa de um teto comum, e valor que depende da vida vira `cond(x < -N, -N, x)`.
- Parada do tempo livre (helper 80015): 255 quadros no máximo (eram 700). Os supers 3000 são isentos pelo próprio BEYOND.
- **Motor** (`Combat::combo_ease`, desligado; só a regra `balanced` liga): passados 250 de 1000 num combo, cada golpe tira menos; cenas (`eased_loss`) param quando golpes e cenas somam 450, mas sempre podem tirar 100.
- **Ao medir:** esperar `round_state() == 2` e os dois no estado 0, com `root_power` e `more_ctrls` ligados. Sem isso os golpes são cortados e a parada do tempo acaba cedo.
- **Medido, 493 (cálculo):** nenhum golpe acima de 450 na cópia, nenhum mais forte que o original; 188 com dano ou perda de vida ajustados.
- **Medido, 32 em luta simulada contra o Ryu** (22 mortais, 10 comuns): os 11 que matavam deixaram de matar (344 a 499; Denji e Midoriya: 450).
- **Em aberto:** 11 mortais não mataram nem no original (falta reproduzir a condição); 20 com cena própria de 600 quadros ou mais parados; 191 golpes sem máximo conhecido; Yugi 1500 precisa das cartas; 63 têm vida, ataque e defesa ajustados pela regra antiga (`stats`), para mais ou para menos. **Não verificado:** luta jogada, celular.

### Escolha do dono do servidor: Solto ou Equilibrado (25/12/2026)

- Viaja como mais um nome em `fight_rules`: `balanced`. Jogo antigo recebe o aviso para atualizar.
- **App do servidor:** "Balanceamento" em `RulesActivity`, separado das mecânicas; padrão Solto. Guardado no fim da lista (`custom:parry,balanced`).
- **Servidor** (`patches/0010-balanced.patch`): com `balanced`, o que a análise antiga bloqueia vira aviso (ela barraria 97 de 98 cópias, pela parada do tempo) e não há bloqueio automático por análise. Listas de bloqueio e perfil falso continuam.
- **Jogo:** `Library::balanced_copy` (receita com `balanced`, nome com `(EQ)`) entra no lugar do lutador; antes do pronto, `keeps_balance` confere o do adversário e, se passar dos limites, a luta não começa (`fightrules.not_balanced`). Mudou um limite em `balance.rs`: suba `RULES` e o `-wN`.
- `rugen online-copy <id> --balanced` cria e confere pela linha de comando.
- **Medido:** as 493 cópias passam na conferência; Thor original é recusado e a cópia aceita, criada em 0,8 s; testes das bibliotecas, de `fightrules` e do servidor (um teste de prioridade de processo já falhava antes, neste celular).
- **Não verificado:** o app do servidor compilado, celular.

### Livre, Oficial e Equilibrado (26/12/2026)

- Solto passou a se chamar **Livre** e entrou o **Oficial**. O app manda sempre um nome em `fight_rules`: `free`, `official` ou `balanced`; o que um app antigo guardou sem nome vira `free`. Sem nome nenhum (servidor oficial, servidor antigo) nada mudou.
- **Livre:** sempre o original (`Copies::Never`), e a análise não bloqueia ninguém. No servidor (`lenient`) também não contam os bloqueios antigos da análise nem a lista do servidor oficial; valem os do dono, perfil falso e falta de sincronia. DESEQUILIBRADO continua pedindo o sim dos dois.
- **Oficial:** quem a análise ou a lista oficial bloqueia entra como cópia (ON), feita na hora (`Copies::Blocked`); os outros, com o original ou a cópia que o jogador já preparou. O servidor julga como o oficial.
- Contra bot do bracket, Oficial e Equilibrado fazem as cópias antes (`botfight::within`).
- **Medido, dois jogos no Linux:** Denji x Midoriya até o fim nos dois modos, Livre com os originais e Oficial com as cópias (ON), aceitas pelo servidor. **Não verificado:** app do servidor compilado, celular, bot do bracket no Oficial em luta.

### Limites do dono e só catálogo (26/12/2026)

- **Limites do Equilibrado** viajam como nomes em `fight_rules`, só os mudados: `hit_`, `combo_`, `scene_` e `stop_` (quadros), com número ou `off` (`MOVED` em `fightrules.rs`, `Limits` em `rugen_fair::balance`). As curvas crescem na mesma proporção; no padrão, as cópias têm os mesmos golpes de antes. `combo_` é só da luta (`Combat::ease_from`), `scene_` é das cópias e da luta (`scene_most`), `hit_` e `stop_` só das cópias. A conferência (`balance::kept`) olha golpe e cena por estado, com os limites daquele servidor.
- Receitas: `RULES` = 2. Toda cópia diz de quem veio (`wugen.from` no `[Info]`); as (ON) da regra 1 são refeitas sozinhas. Das equilibradas ficam a do padrão e a de um outro conjunto de limites.
- **`catalog`** (nos três modos): meu lutador precisa ter a `fingerprint` do `catalog.json` atual, senão a escolha é recusada com aviso; o jogo confere também o do adversário antes de começar. O original não tem como mentir; **a cópia diz a origem dela, e um jogo adulterado poderia mentir aí** (os limites continuam conferidos).
- `rugen online-copy <id> --balanced --rules hit_300,stop_off` cria e confere.
- `ONLINE_VERSION` não mudou: jogo antigo não conhece os nomes novos e pede atualização.
- **Medido, dois jogos no Linux:** Equilibrado com `hit_200`, `stop_60`, `combo_off` e `catalog`, Denji x Midoriya (EQ) até o fim, mesmo vencedor; lutador fora do catálogo recusado na escolha (Livre) e, vindo do adversário como cópia (ON), antes de começar (Oficial). Cópias conferidas em lutadores do celular, com limites apertados. **Não verificado:** app do servidor compilado (só os recursos), telas no celular, bot do bracket com limites ou catálogo em luta.

### Teste com dois jogos (25/12/2026)

- Na leitura `Servers` as somas dão a volta (`wrapping`), como no servidor em release; na `Exact`, saturam. As cópias e a conferência usam `Exact`, que lê todos os controladores.
- **Medido, dois jogos no Linux, no mesmo aparelho:** Equilibrado, Denji (EQ) x Midoriya (EQ) até o fim, mesmo vencedor nos dois e resultado aceito; Midoriya original levado por um intermediário que esconde a regra: recusado pelo outro jogo (`state 3019: hitdef damage 9999`); Solto: KFM x KFM até o fim, sem cópia, e Shiryu bloqueado como antes.
- **Não verificado:** celular com toque, outros lutadores EQ em luta entre dois jogos.
- **Juntado com a main `f1d8ea7` (26/12/2026):** testes de `rugen`, `cns`, `fair`, `content` e `sim` sem falha; a luta Equilibrada repetida até o fim, mesmo vencedor e 4176 quadros nos dois. Texto novo em japonês: use caracteres que já existem em `ja.toml`, ou gere as fontes `*-ja` dos temas de novo (um teste confere).

### Luta contra bot do bracket no Equilibrado (26/12/2026)

- Com `balanced`, `start_bot_fight` faz as duas cópias (EQ) numa thread (`botfight::balanced`, `bot_prep`), confere com `keeps_balance` e só então abre o VS. Nunca usa o original: se a cópia do bot falha, tenta outro lutador (até 5); se a do jogador falha, avisa e a luta não começa. Sem `balanced`, tudo como antes.
- LUTAR COM O BOT só responde depois que o servidor disse as suas regras; durante o preparo a página diz PREPARANDO SEU LUTADOR.
- **Medido** com um jogo de verdade no Clash e o segundo jogador por script, bracket de 8: Equilibrado, Midoriya (EQ) contra Denji (EQ) até o fim e resultado no servidor; Solto, originais, também até o fim. **Não verificado:** celular, dois jogos de verdade, modo ARENA.
- O aviso de regras fala do Equilibrado à parte (`balanced_note`, `FightRules::line`, `title`): ele não conta como mecânica.

## Lutador preso nas regras do adversário (26/12/2026) e versão online `0.8.0-w2`

- **Relato:** golpes não saíam, só o movimento e alguns comandos. Defeito antigo do motor, também offline e em Solto; não veio do Equilibrado.
- **Causa:** quem leva um golpe comum enquanto está num estado do adversário (agarrão, cena) deve voltar às próprias regras, como no Ikemen (`changeStateEx(5000, pn)`, com `pn` do próprio). `tick` usava `change_state`, que mantém o dono. A vítima levantava com controle, mas sem o próprio estado -1, onde ficam os golpes.
- **Conserto:** `self_state` nos estados 5000, 5010, 5020, 5070 e 5080 (`world.rs`). Teste `a_hit_out_of_a_custom_state_gives_the_player_back`.
- **Medido:** computador contra computador, 6 sementes de 12000 quadros, Thor (EQ) x Yugi (EQ) e Midoriya x Denji: antes, alguém preso nas 12 lutas (até 821 quadros); depois, nenhuma. A gravação da partida 1007 do celular, em que ninguém ficou preso, dá o mesmo resultado.
- `ONLINE_VERSION` subiu para `-w2`: jogo antigo e novo simulam diferente. A trava (`ONLINE_GOLDEN`) não acusou, porque não há agarrão nas lutas dela.
- **Não é defeito:** o Yugi gasta uma carta por golpe (`var(35)` a `var(40)`) e só recupera com baixo + S (estado 900). Na primavera de ESTAÇÕES todo golpe tira metade e os dois recuperam vida.

## Frame data com dano e defesa (26/12/2026)

- **Pedido:** levar do BEYOND para o painel FRAME DATA do Treino o dano, o tipo de defesa e a troca de lado.
- **Jogo:** `training.rs`. `Blows` guarda o dano do último golpe, do combo e o maior combo, como se defende (`Guard`, do `guardflag` e `attr`) e a troca de lado até 10 frames antes do golpe. Painel com cinco linhas nos seis temas.
- **Correção junto:** o medidor só via o contato do corpo; agora vê também o de ajudantes e projéteis (`Sample::struck`). Antes, 19 de 170 golpes medidos não mostravam a vantagem.
- **Medição:** `measure_real_fighters` (ignorado; `WUGEN_ROOT`, `WUGEN_FIGHTERS`). Nos 36 lutadores do celular, 173 golpes: com a margem da resposta em 0 ou menos, 0 de 26 punições acertaram; com 1 ou mais, 116 de 129.
- **Achado, não mexido:** `AssertSpecial unguardable` é lido, mas nada na simulação o usa: o golpe ainda pode ser defendido. **Decisão do dono (26/12): deixar assim, não quer golpe indefensável.**
- **Não verificado:** no celular.

## Treino: controle do adversário (26/12/2026)

Painel BONECO da pausa do Treino (`training.rs`; só offline):

- **QUEM CONTROLA**: BONECO (as opções abaixo), VOCÊ (os controles do P1 movem
  o P2 e o P1 fica parado) ou CPU, com NÍVEL 1 a 8. Só aparecem as linhas que
  valem para quem está no controle.
- **IMORTAL**: só o P2; a vida volta quando o combo acaba (`Player::no_ko`).
- **ATACAR**: um botão ou ALEATÓRIO, a cada 40 quadros livres; junta com PULO
  e AGACHAR. Em muitos lutadores só A e B atacam sozinhos: o ALEATÓRIO tenta
  outro logo que um não faz nada; um botão fixo sem golpe fica sem efeito.
- **START sozinho**: na entrada do round o P2 aperta S (a escolha de classe
  dos lutadores do JUMP esperava uns 30 s). O P1 continua escolhendo a dele.
- IMORTAL e o nível da CPU mudam o mundo: vão em `Edits`, gravados no replay.
  Durante as LIÇÕES nada disso vale; gravando ou tocando um slot, a CPU solta.
- As linhas do painel passaram de 52 para 44 px, nos 6 temas.

## Mecânicas explicadas em GOLPES (26/12/2026)

Pausa → GOLPES ganhou o grupo MECÂNICAS (`screeninfo::mechanics`), com uma
explicação de até duas linhas por item (`Move::note`; linha `item.noted` nos 6
temas; textos `moves.m_*` nos 11 idiomas).

- Só para lutadores do molde do BEYOND JUMP, reconhecidos pelos estados dele
  (30990, 99614, 99100 e o comando `superdash`). Os 35 do celular entram.
- A CLASSE sai de `var(1)` do estado 30990 (1 Caster, 2 Fighter, 3 Hunter,
  4 Tanker, 5 Ranger, 6 Warrior); SEGUNDA FORMA só com `var(3)` maior que zero
  (Akame, Emi, Knuckles e Pucci).
- Uma mecânica cujo estado falta no lutador não aparece.
- Ao mudar texto em japonês com letra nova: `rugen fontgen --roles` e
  `rugen ui-gen --theme` de cada tema.
- Descrição golpe a golpe: o dono não quer. Quer que a lista tenha TODOS os
  comandos. Por isso ela inclui os golpes básicos (`Group::Normal`), os
  ajudantes (ASSIST) e os golpes com condição de dupla só num dos gatilhos
  (o Ultimate do Killer B, Sasuke e Shiryu sumia), e o custo entende
  `powermax / 2`. Nada é cortado para caber: a lista tem páginas.
- Conferir com `mechanics_of_real_fighters` (ignorado; `WUGEN_ROOT`,
  `WUGEN_FIGHTERS`), que imprime a lista de cada lutador.

## Seleção: retrato para todos (26/12/2026)

O Strike trocava o retrato pelo sprite parado assim que o lutador estava
instalado; os ainda não baixados ficavam com o retrato. O dono não gostou da
mistura: agora `Roster::figure` mostra a arte ou o retrato grande (9000,1), e o
sprite só quando não há nenhum dos dois. Exceção, em todos os temas: enquanto
se escolhe a cor, aparece o sprite na cor; escolhida, volta o retrato.

### Cor de cada etapa no Strike (26/12/2026)

Faixa do topo, CONFIRMAR, moldura da carta, luz de fundo e linha do nome usam
a cor da etapa: P1 vermelho, P2 azul, equipe (Turns, Simul e Tag) violeta,
ajudante amarelo; dois cursores juntos, faixa de vermelho a azul. Vem de
`mark` (`Roster::mark_json`), uma por vez. Só o tema Strike desenha.

## Wugen Server para Windows e Linux (26/12/2026)

Na main do Wugen-Server desde 26/12 (`aed2382`, 0.1.17), com o ok do dono.

- `desktop/` (Rust, egui, visual do Strike): Túnel, Direto (pede a porta ao
  roteador por UPnP) e Mesma rede; regras, backup e textos iguais aos do app.
- `patches/0011-direct.patch`: `RUGEN_DIRECT=1`. O jogo não mudou: já aceita
  `http://ip:porta`.
- `scripts/build-desktop.sh`, `.github/workflows/desktop.yml` e a página
  `docs/index.html` (GitHub Pages: main, `/docs`).
- Testado no Linux ARM: rede local, túnel real, backup e restauração, e o Direto
  com o roteador do dono (abriu a 7777 e devolveu ao parar). Para Windows só
  `cargo check`: nunca foi aberto lá.
  Nenhuma luta foi jogada por esse programa.

## Modos 3D (27/12/2026), ramo `modo-3d`

### Estado em 28/12/2026 (retomado)

- Tudo o que está pronto está em `origin/modo-3d`: corrida com dois toques mais
  lentos (`8d8a5fd`), defesa a 1/4 do dano nas arenas (`arena_chip`, `CHIP`) e
  cancelar golpe em PULO (`9725089`, APK 127). Falta o teste do dono.
- **Cancelar em PULO** (`pad_leap` em `pad.rs`): só nas arenas e só o jogador. O
  toque durante o golpe é guardado (`KEEP`) e entregue como `holdup`/`up` quando
  o golpe toca; quem decide é a regra do lutador (BEYOND: estados 200-499 e
  600-699; no chão só com o inimigo no ar, estado 41; no ar uma vez, estado 45).
  Golpe que acerta por projétil ou ajudante não cancela, como no BEYOND.
- **A main foi juntada** (até `481be6b`). Nas arenas, `carry_grabbed` corre depois
  de `free_settle` e põe quem é segurado na linha de quem segura (`free_bound`).
- BEYOND 1.0.9 lido em 28/12: modos 3D quase iguais (`COMO-FUNCIONA.md`).
- Em 18 lutas simuladas (antes das builds) o jogador ganhou 1.

### APK de teste ao lado do publicado, 29/12/2026

Fora da `main`, `android.yml` passa `-PrugenTest`: o APK sai como outro
aplicativo (`io.github.wanderlanlima.wugen.teste`, "Wugen Teste", ícone
vermelho) e instala ao lado do publicado. A pasta `Wugen` é a mesma para os
dois (lutadores, ajustes, builds); o que é privado de cada app não é: a chave
do dono fica só no aplicativo publicado, então o Modo Adm publica por ele. O
de teste não procura atualização, e o link de convite `rugen:` abre o
publicado.

### HUD novo das arenas (31/12/2026)

Pedido do dono, com desenho e prompt feitos em outra IA (pasta `Hud 3d` no
Download do celular). Duas etapas, as duas feitas; mudam o que está em "Builds
nas arenas", logo abaixo (GOLPE, botões 1 a 3, tela de golpes e editor de
combo saíram).

1. **Feita.** Pad `app/src/touch/hud3d.rs`, imagens em `motif/hud3d` (webp
   menores que os originais, por memória; o dragão pede crédito, `LICENSE.txt`).
   - A, B e C: tocar = golpe; deslizar para a esquerda = especial para trás,
     direita = para a frente (sempre na tela, sem olhar o lado do lutador);
     o golpe sai quando o dedo solta; desde 01/01/2027 deslizar mostra as duas opções na hora e o especial sai ao soltar;
     parado 12 ticks abre as opções (aí solta ao levantar; voltar ao meio
     cancela). Antes o golpe saía ao segurar e atrasava 70 de 81 deslizes do dono.
   - Especial pedido no meio de um golpe espera ele acabar; e o especial segue o
     inimigo até soltar o golpe (`World::pad_follow`; não na mira SUAVE).
     Medido com 60 lutadores e alvo andando de lado, de perto: Brawl 126 -> 309
     de 420 golpes acertam, Free Arena 213 -> 337.
   - A casca do inverno e do bônus de armadura não anula mais, nas arenas, quem
     agarra (`arts_absorb`): anulava ULT inteiro.
   - Para a luta vai como botões: letra, Z + letra (frente), Z + Y + letra
     (trás). `pad.rs`: `MOVES` = 6, espera de cada um (`COOL`) mantida.
   - KI vira ULT cheio; precisa soltar e tocar de novo.
   - Ki só enche batendo, apanhando, carregando ou com item
     (`World::arena_earns` barra o resto que os arquivos do lutador dão).
   - Os itens sorteados ficam desligados nas arenas (`play.rs`).
   - EFEITOS DOS BOTÕES 3D nas opções (`[touch] effects`).
2. **Feita.** Build de 2 itens e 1 passiva (`skills::Build`: `items`, `bonus`).
   - Tela refeita (`buildscreen.rs`, `strikescreens/build.toml`, só no Strike):
     uma recomendada (Poção, Esfera Azul, Foco) e três do jogador por lutador, em
     `builds.json`, campo `kits` (o que o arquivo tinha antes é ignorado).
     Escolha de golpes, editor de combo e `trial::chain` saíram.
   - Itens (`skills::ITEMS`): os 19 menos Coração, Pedra Frag, Pena do Fluxo
     (sistemas desligados nas arenas) e Faca Dissipadora (o computador não tem
     efeito para tirar). Cada um uma vez por round; no Treino voltam após 5 s
     (`Free::again`). O computador não leva itens nem passiva.
   - Botões: Z + KI = item 1, Z + DASH = item 2 (`pad_read`, `pad_item`). O
     botão fica apagado quando o item não faria nada (`item_foe`).
   - Bomba e Topázio sabem do chão 3D (`arts::apart`, `perks::pull`).
   - Passivas: as cinco `Bonus` de antes, `Drain` (5% do dano vira vida),
     `Fury` (+15% com 30% de vida ou menos) e `Last` (uma vez por luta fica com 1
     de vida; 1 s sem morrer). Golpes que tiram vida sem acertar
     (TargetLifeAdd) não contam para as duas primeiras.
   - Desenhos dos itens feitos aqui (`motif/hud3d/item_*.webp`).

### Builds nas arenas (Free Arena e Arena Brawl), 28/12/2026

Ideia do dono, no estilo do Smash Legends. Quatro etapas; a 1 está feita.

1. **Feita.** Oito botões: GOLPE, três habilidades (B, C, Z), ULT (S), PULO,
   DASH e DEFESA. DEFESA + GOLPE = agarrão. Build automática
   (`skills::Build::auto`): dois especiais, um super, a ultimate e A+A+A.
   - Habilidade não pede nem gasta ki: tem espera (`pad::COOL`, 5 s especial,
     13 s super), que só corre depois que ela acaba. A ULT gasta a barra toda;
     sem barra cheia, segurar ULT carrega o ki.
   - A barra cheia vale pelo despertar do BEYOND (ajudante 30990, `fvar(8)`),
     só enquanto a regra que começa o golpe é lida (`pad_door`/`pad_shut`).
   - O computador obedece às mesmas esperas e só usa a build dele
     (`pad_begins`, chamado em todo ChangeState dos estados -1 a -3).
   - Quem larga a tela (`ScreenBound` 0) mede a borda pela imagem
     (`free_edges`): sem isso a ultimate do Diego nunca acabava.
   - A ultimate do Majin Vegeta é a explosão suicida: mata os dois, como na
     luta comum.
   - Corrigido junto: na Free Arena aberta pela luta normal os botões da arena
     nunca eram ligados (`play.rs` só punha `free.on`).
2. **Feita.** Tela MONTE SUA BUILD (`app/src/buildscreen.rs`,
   `strikescreens/build.toml`), depois do cenário e antes da tela VS, nas duas
   arenas e no Treino em arena; só no tema Strike (nos outros, build
   automática).
   - Uma recomendada e três do jogador por lutador, em `builds.json` na pasta
     do jogo, pelos nomes dos comandos (uma atualização do lutador não
     embaralha). Mudar a recomendada cria uma do jogador.
   - Um super só: escolher outro troca os dois de lugar (`Build::put`).
   - Os arquivos dos lutadores não dão nome aos golpes: a tela mostra a pose,
     o dano e se acerta de longe, medidos na hora por `sim/src/trial.rs`
     (cerca de 1 s por lutador, numa linha de execução à parte).
   - A build vai em `SimRules::builds` e fica no replay. Dois jogadores: a
     tela aparece uma vez para cada um.
   - Carga de ki: no máximo 270 quadros para encher (`FILL`, `pad_fills`), por
     causa do Android 17, que levava quase 50 s; só para o jogador.
3. **Feita.** Editor do combo do GOLPE, na mesma tela (botão EDITAR COMBO):
   até cinco lugares com A, B, C ou, só no fim, a habilidade do botão 1, 2 ou
   3 (`Build::link`, `BLOWS`). Guardado em `builds.json`, campo `chains`
   ("aaab2"); arquivo sem ele continua valendo.
   - `sim/src/trial.rs::chain` segura o GOLPE com a build ao lado de alguém
     parado e diz, lugar por lugar, se emenda (`Tie`), o dano e a pose. É o
     mesmo caminho da luta.
   - Um lugar anda quando o lutador começa um golpe por causa de um botão
     (`pad_links`); o que ele emenda sozinho é do mesmo lugar.
   - O quarto golpe tira 80% e o quinto 65% (`WORN`); habilidade tira tudo.
     Só o jogador.
   - A habilidade do fim espera o golpe anterior acertar (`LAST`) e a recarga.
4. **Feita.** Prévia e bônus.
   - Prévia (`app/src/film.rs`): o golpe tocado por último, ou o combo, em
     movimento num quadro da tela. `trial::watch` repete o golpe, `Camera`
     anota o que há em cada quadro e `film` desenha tudo pelo processador numa
     imagem só (até 36 quadros, 6 s), com paletas e PalFX. 0,1 a 1 s por golpe
     na versão otimizada. Fica só a última imagem na memória (`FILM`).
     Efeitos presos à tela inteira ficam de fora.
   - Bônus (`skills::Bonus`, números em `pad.rs`): força +12% nos golpes do
     combo, defesa -10% de dano, agilidade dash 30% mais cedo, foco
     habilidades 15% mais cedo, energia +20% de ki. A recomendada, e build
     salva sem bônus, leva foco. O computador e os outros temas não têm bônus
     (`Bonus::None`), e assim os replays antigos continuam valendo.
   - Dano que não passa por HitDef (TargetLifeAdd, em agarrões e ultimates)
     não conta para força e defesa.
5. **Feita (29/12).** Pares, transformação e botões no tema.
   - Cada botão só escolhe entre dois golpes: 1 = especiais 1 e 2, 2 =
     especiais 3 e 4, 3 = supers 1 e 2 (`Build::choices`). A recomendada é 1,
     3 e super 1 (também a do computador); build salva antes disso é acomodada
     (`build_of`). Lutador fora do padrão: os especiais lidos vão para 1, 3, 2
     e 4, para cada botão ter um.
   - Transformação: 76 dos 495 do catálogo, todos pela mesma regra (comando
     `down_x`, despertar do ajudante 30990, estado em `var(3)`). `pad_forms`
     pergunta à regra do próprio lutador e guarda o estado em `Pad::form`;
     `PadView::form` faz aparecer o botão TRANSFORMAR, que manda DEFESA + ULT.
     O despertar enche batendo, apanhando e carregando (`fvar(7)`, uns 6 s só
     carregando) e dura cerca de um minuto. A volta ao normal (`var(4)`, 23
     lutadores) não é oferecida.
   - A tela da build mostra só a forma inicial.
   - Botões: `touch.rs::button`, com as cores do `pad.toml` do tema; ícones
     desenhados por `sign_image`. Tema sem `pad.toml` continua com os discos.

**Mudou do APK 117 ao 123** (tudo só nas arenas): voo e pulo com inércia,
câmera mais longe, trombada no voo, limites pela borda real do cenário, luta 7%
à esquerda com botões na tela, avanço no golpe e respiro ao levantar, combo
solta após 210 quadros, CPU espera quem está caído, defesa sem andar, corrida
com dois toques em qualquer direção.

**Falta:** puxar a luta para o centro; Roman Cancel apaga o cenário; chão que
quebra, objetos de arremessar, fogo/gelo/eletricidade; cenários na escala do
BEYOND; online (etapa 5).

**Regras do dono:** mudança só nos modos 3D, perguntar antes de tocar em outro
modo; o jeito como a câmera gira está perfeito, não mudar.

**No celular:** em 28/12 o dono apagou a pasta do BEYOND (41 GB). Não se sabe se
tem cópia; sem ela não dá para consultar os originais nem converter lutadores,
e `beyond-3d/terreno/run.py`, `pcln.py` e `gotypes.py`, que apontam para ela, não
rodam. A leitura do motor está em `/root/wugen/beyond-3d` (`COMO-FUNCIONA.md`,
`pseudo`). A pasta `Wugen` do celular também foi zerada: 4 lutadores, nenhum
cenário; baixar de novo pelo catálogo antes de testar. O APK 123 saiu do
Download. Scripts da última sessão em `/root/wugen/beyond-3d/ferramentas`.

Tudo no ramo `modo-3d`, nada na main: cada envio e cada APK precisam do ok do
dono. Só offline; `ONLINE_VERSION` é a da main (`-w3`), e a luta comum é a dela.

- **Etapas:** 1 cenário `.glb`, 2 Depth Versus, 3 Free Arena, 4 Arena Brawl
  (sem chão que quebra): prontas. **5, online: não começada.**
- **Commits:** `6c58c2e` (↑↓ andam no Depth Versus, PULO salta; cenários até
  100 MB; miniaturas 3D), `29e8946` (mapas 2D e 3D separados; chão dos mapas
  640x480), `b621471` (Arena Brawl).
- **APK:** o 116 (run 52111008721) sai do `b621471` e inclui tudo; disparado em
  27/12, vai para Download como `Wugen-modo3d-116-teste.apk`.

### Onde está

- `sim/src/depth.rs`, `free.rs`, `brawl.rs`; `sim/src/ground.rs` lê as alturas
  do próprio modelo do cenário quando a luta carrega. Com a escala do BEYOND,
  quase todos os mapas comparados deram 92 a 100 % das alturas iguais; o Dream
  fica uns 23 abaixo por igual, e o Time Chamber não foi remedido depois que
  o jogo passou a ler também as partes transparentes.
- `app/src/stage.rs` (`Scenery`, `ground`, `free_view`): a câmera livre desenha
  as alturas 1:1, para lutador e cenário baterem (`World::free_point`).
- `app/src/stage3d.rs`: listas por id. Free Arena 20, Arena Brawl 18, Depth
  Versus 80; 7 não oferecidos. **Mapa 3D novo no catálogo entra aqui**, senão
  conta como 2D até ser baixado.
- Menu ESPECIAIS só no tema Strike; nos outros, Treino > PROFUNDIDADE.
- Testar: `rugen play A B --stage x.def --depth | --free | --free --brawl`.

### Arena Brawl

PULO no ar voa (gasta poder), segurar sobe, PULO + ↓ desce. Velocidades, voo e
arremesso são constantes no topo de `brawl.rs`, ajustadas por conta, sem teste
na mão. Falta em relação ao BEYOND: chão que quebra, objetos de arremessar,
gelo e fogo no terreno, derrubar ao voar contra o inimigo.

### Botões e câmera das arenas (`5d57dae`, APK 117)

`sim/src/pad.rs`: nas duas arenas não há comandos de direção; C + botão é um
especial, X dash (3 cargas), Y defesa. `sim/src/skills.rs` acha o golpe de cada
botão (`cargo run -p rugen-sim --example skills -- X.rgc/X.def` lista). As
exigências do lutador continuam: a ULT do Yuta pede o despertar (segurar KI).
A câmera (`free.rs`) abre o zoom para caber os dois e para nas cenas de super.
Sim 240 e app 379 testes passaram. Os botões podem cobrir o inimigo à direita.

### Mapas jogáveis (29/12/2026)

- O que fica entre a câmera e o lutador mais próximo some em grãos
  (`scene.wgsl`, `gone`; `SceneView::open`), nos dois modos de arena.
- Botões e direcional de toque ficam transparentes sobre um lutador
  (`touch.rs`, `under`/`given`; `Match::bodies`).
- Free Arena: desde 31/12/2026 usa o mesmo chão da Arena Brawl (`ground.rs`,
  `brawl_ground`): mapa inteiro, câmera aberta, seta para o inimigo e computador
  que contorna paredes. Só a Brawl voa, pula mais alto e arremessa mais longe
  (`in_brawl`); o que é do chão pergunta `in_free`.
- Nada invisível segura ninguém (31/12/2026). Muitos golpes jogam a vítima "até a
  borda da tela" (`BackEdgeBodyDist`) e o estado seguinte a devolve. Para eles a
  borda chega a 600 de onde o estado começou (`FLING`, `brawl_edges`), sem parar
  ninguém, e `brawl_onward` não deixa a vítima voltar. Numa parede de verdade
  ela para e cai, sem quicar.
- Fotografados com roteiro: Free Arena 20 mapas, Arena Brawl 18. Falta o dono
  jogar. O pedaço branco do RockyArea, junto ao morro, foi corrigido.
- Fotografar com no máximo duas lutas por vez: três e quatro derrubaram a
  sessão. Nunca compilar junto.
- Fluidez: o modelo é cortado em blocos e só os que a câmera vê são desenhados
  (`scene.rs`, `cut`/`sees`); as figuras saem da memória depois de irem para a
  GPU (`stage.rs`, `spent`); cada parte guarda só os vértices que usa (`glb.rs`).
- A câmera nunca salta: desliza até um limite por quadro (`free.rs`, `glide`) e
  corre atrás de quem ficaria fora da tela (`hurry`).
- O que some na frente da câmera some também em volta de cada lutador
  (`SceneView::who`). Onde atrás só há algo 400 unidades abaixo do piso (o fundo
  preto do céu), o morro continua visível (`scene.wgsl`, `behind`): era a mancha
  preta do BT3_MuscleTower.

### Câmera e mira das arenas (29/12/2026)

O dono achou a câmera do APK 148 boa, "mas com algo estranho". Comparado com o
BEYOND 1.0.9 (`ArenaFree.lua` e o motor), viraram duas opções, na pausa da luta,
em OPÇÕES › GAMEPLAY e no painel EXIBIÇÃO do Treino. O padrão não mudou.

- `game.arena_still`, CÂMERA AUTOMÁTICA / MANUAL: na manual (a do BEYOND) ela nunca gira
  sozinha (0° na Free Arena, 45° no Brawl; inclinação 24° / 35°; zoom de perto
  até 0,45 no Brawl; afasta a 0,12). Arrastar o dedo numa área sem botão gira e
  inclina, dois toques voltam ao começo (`touch.rs`, `look_area`; `Feel::drag`).
- `game.arena_soft`, MIRA FORTE / SUAVE: na suave o golpe vira no máximo 20°,
  o que sai de corrida, dash ou voo segue a direção em que ia, e não há o passo
  à frente (`pad_lunge`). Só para o jogador; o computador mira como antes.
- `sim/src/free.rs`, `Feel`; muda no meio da luta e o replay guarda cada mudança
  com o quadro (`Replay::feels`). Nunca no online.
- O dono testou no 150: ficam as duas opções, a automática é a melhor no celular
  (padrão), e os nomes não podem ser WUGEN / BEYOND.
- Falta: girar pelo mouse e pelo controle.

### Testes

Em `b621471`: sim 234, app 378 e render 4 passaram. O computador voando atrás
do inimigo está programado, mas não foi visto numa foto nem tem teste próprio.

### Mecânicas e elementos do Arena Brawl (31/12/2026)

Pedido do dono, a partir do BEYOND 1.0.9 (`toggles` em `ArenaFree.lua`, `vxIgnite`,
`vxFreeze`, `vxElectrify` no motor).

- SPECIAL › ARENA BRAWL › MECÂNICAS: voo, choque de golpes, arremessos, velocidade
  e elementos, todos ligados. `GameCfg::brawl_*`, `sim/src/free.rs` `Wild` (dentro
  de `Feel`, então o replay guarda; replays antigos ficam sem elementos). Só o tema
  Strike tem a página. Nunca no online.
- `sim/src/elements.rs`: ajudante ou projétil cuja caixa de ataque chega perto do
  chão deixa uma mancha. Fogo 360 ticks, 6 de vida a cada 10 (nunca o último ponto,
  poupa o time de quem fez); gelo 600, escorrega (0,88) para todos; eletricidade
  300, anda a 60 % (no BEYOND é só visual).
- O elemento é achado como no BEYOND (`vxGuess`, `vxPalHues`), a pedido do dono:
  palavras no `name` do ajudante (`WORDS`; sem nome, vale o do lutador), senão as
  cores da paleta, que só dizem fogo (60 % quentes, 16 ou mais). Projétil não tem
  nome: só cor. Por cima, a nossa lista por lutador (`KNOWN`); Todoroki e Sasuke
  têm dois e a cor escolhe. O BEYOND só tem três regras: Terumasa, Nadya e Yi.
- Eletricidade com mais amarelo que azul na paleta é amarela (`Volt`), igual à outra.
  Laser: chão queimado e de vidro por 2400 ticks, só visual; um em quatro deixa
  eletricidade por 150.
- Desenho: `app/src/elements.rs`.
- **Definido à mão** (31/12, pedido do dono: a identificação automática fica
  congelada, o resto é ele quem diz): Modo Adm › LUTADORES › ficha › LUTA ›
  ELEMENTOS NO CHÃO (`adminscreen/paints.rs`). Mostra os golpes de `skills.rs` em
  movimento (`film.rs`, com as marcas no chão), o que o automático acha de cada um,
  e sete escolhas por golpe ou para o lutador todo.
  - No motor: `elements::Paint` por lutador, em `Free::paint`. Ordem: o golpe, o
    lutador todo, `KNOWN`, nome, cor. `blame` guarda em que golpe cada ajudante e
    projétil nasceu; só roda se algo foi definido. Num golpe definido, a caixa de
    ataque do próprio lutador também marca, e de mais alto (`OVER`).
  - Guardado no painel (`Fighter::paint`, `paint.rs`), pelo nome do comando. O que
    ainda não foi publicado fica também em `Wugen/elementos.json`: já vale naquele
    aparelho e é o mesmo para o Wugen e o Wugen Teste, que têm rascunhos separados.
    Some ao publicar. O replay guarda (`SimRules::painted`). Um Modo Adm mais antigo
    apaga esse campo do painel ao publicar.

### Arcade nas arenas 3D (29/12/2026)

- Em ESPECIAIS, FREE ARENA e ARENA BRAWL abrem uma escolha: CONTRA A CPU ou
  ARCADE (`special.rs`, `ways`; `UiScreen::special`). São os modos
  `Mode::FreeArcade` e `Mode::BrawlArcade` (`Mode::floor` diz a arena).
- Seis lutas (`LADDER`), cenários 3D sorteados sem repetir (`floor_stages`: os
  instalados; sem nenhum, um do catálogo, que a tela VS espera baixar), a build
  da primeira luta vale a escada toda (`Run::builds`), nível da CPU +1, +2 e +3
  nas lutas 4 a 6 (`Run::level`). Perder não acaba a escada: CONTINUAR repete a
  mesma luta (`Run::again`) e conta em CONTINUES. Sem ajudantes.
- Adversários dos três arcades são sorteados sem repetir e nunca o próprio
  lutador (`Run::draw_foe`). O Time Attack ainda segue a conta fixa
  (`next_foe`): o dono não foi perguntado.
- Falta: equipes e co-op; a tela de quem zera não foi vista numa foto.

### Piso e luz dos cenários 3D (29/12/2026)

- Uma parte com transparência que fica toda a até `SHEET` (10 unidades) do piso
  dos lutadores agora conta como piso (`stage.rs`). O vazio da arena foi de 65 %
  para 0 % no ub_herostadium e de 44 % para 0 % no BT3_TimeChamber, que deixou
  de começar dentro da casinha.
- `Scenery::painted` mede o brilho do piso e escolhe a potência da luz pintada
  no modelo (`SceneView::light`, `scene.wgsl`): clareia BT3_CityRuinsNight e
  BT3_DestroyedNamek. Só nos modos 3D fora do online; mapas claros ficam em 1.
- O chão de imagem escura também clareia (`gain` em `stage.rs`, `lit` em
  `scene.wgsl`): o ganho leva o piso a `SEEN` (0,42), no máximo `MOST_GAIN`
  (2,2), e o que já é claro não estoura. O dono notou os mapas escuros no 149.
- Falta: arbustos na frente da câmera (SatanCity), a grade do KarakuraRooftops e
  o inimigo atrás dos botões.

### Falta

- Teste do dono no celular (116): fluidez, tempo de carregar, voo, arremesso,
  câmera, e se o controle novo do Depth Versus agradou.
- Imagens JPEG nos modelos (Abandoned Subway, Cooling Room, Da Poolroom, Shady
  Garage), `yshift` da câmera, MAAB Stage 4 (180 MB), figura dos mapas 3D ainda
  não baixados (vem do catálogo, sai azul).

Cenários copiados de jogos (BT3 e outros) nunca vão para o GitHub, que é
público, nem a pasta local `/root/wugen/beyond-3d` (leitura do BEYOND e os
medidores `medidor` e `terreno`).

## Golpes de todos os lutadores conferidos (28/12/2026) e versão online `0.8.0-w3`

- **Pedido do dono:** conferir se as habilidades saem em todos os lutadores; suspeita na ultimate do Akainu.
- **Como:** os 495 `.rgc` do catálogo, cada comando a 45, 110 e 200 de distância, contra o Zoro parado (e outra passada com ele atacando), no motor publicado e no corrigido. Sem gravação no repositório: a ferramenta foi temporária.
- **Correções em `crates/sim`:**
  1. `update_camera` ignorava `ScreenBound` sem `movecamera`: a câmera seguia quem sai da tela (Akainu, Homem-Aranha, BrookPTS).
  2. `tick` pulava o adversário congelado por `Pause`/`SuperPause`: o golpe acertava e era esquecido, sem dano (Kuwabara, Neferpitou, Sanemi, Mitsuri, Estarossa, Light). O golpe também o solta pelo tempo do impacto, só naquela pausa.
  3. `ChangeAnim` para ação que falta no AIR fazia o lutador sumir sem caixas (All Might, Gohan Beast). Continua na animação que tinha; só o ajudante que nunca teve uma fica sem desenho (Goku).
  4. `TargetBind` (`Bind::grab`) acaba com novo golpe de quem segura, com `TargetDrop`, quando o alvo sai do estado de dano ou quando quem segura apanha (Ushiwakamaru, Takizawa).
  5. Quem é segurado no ar leva a velocidade de quem segura (`carry_grabbed`; não no chão, nem no tremor do golpe, nem por ajudante, senão Lily, Rohan, Guts e outros erram): no super 1 do Minato o adversário voava para trás e o Rasengan passava longe (1 golpe, 10 de dano; agora 30 golpes, 188).
  6. `SelfState` para estado 5000 a 5999 que ninguém define cai em 5050 (Shao Kahn, 5090).
- **Resultado nos 495:** 12 golpes que davam 0 de dano passaram a acertar (os citados até o item 3, mais Killer B skill_3 e Madotsuki skill_4); 12 lutadores deixaram de travar alguém; nenhum golpe deixou de acertar. A ultimate da Sakuya perdeu uns 250 de dano que só vinham do defeito 2, em parte das vezes.
- **De propósito diferente do Ikemen:** ajudante destruído solta o alvo no estado em que ele está. Mandá-lo para 5050 cortava o agarrão do Andy.
- **Defeito do arquivo do lutador, não mexido:** Kaido super_2 (só a CPU sai do estado 1333), Mai skill_3 (`AnimElem = 9 > 0`, sem vírgula: ela sobe para sempre), Broly skill_3 colado no adversário (trava em 1202).
- **`ONLINE_VERSION` subiu para `-w3`.** Os valores de `ONLINE_GOLDEN` ainda são os antigos: faltava o MUGEN 1.1b1 de `reference/`. Quem o tiver grava os novos sem subir a versão de novo.
- **Não verificado:** no celular.

## Modo Adm em cinco áreas (28/12/2026)

- **Pedido do dono:** o Modo Adm era confuso e faltavam funções. Plano em quatro etapas, todas feitas.
- **Áreas** (`AREAS` em `adminscreen/hub.rs`): INÍCIO; CONTEÚDO (lutadores, cenários, músicas, enviar, pendentes, lixeira); DIVULGAÇÃO (lançamentos, tela inicial); JOGO (modos e online, balancear); SISTEMA (saúde, números, registro, segurança). PUBLICAR e PRÉVIA ficam na barra de baixo, em qualquer página. Voltar passa por INÍCIO antes de sair. `adminscreen.rs` guarda as páginas antigas; `hub.rs`, as novas.
- **INÍCIO:** números e o que espera o dono, cada linha com o botão que resolve.
- **Ficha:** ABRIR FICHA (ou EDITAR TODOS) troca os 14 botões por quatro partes: IDENTIDADE, SELEÇÃO, LUTA, ARQUIVO. Só ARQUIVO vale na hora; o resto é rascunho, e cada página diz qual das duas regras vale. Cenários e músicas têm nome, autor e esconder (`Panel.stages`, `Panel.songs`).
- **Dias** (`schedule.rs`): `Fighter.days` guarda início e fim de escondido, manutenção, novidade e destaque. O efeito sai de `schedule::at`; `panel::turn` relê a cada 600 ticks. Meia-noite de Brasília, relógio do jogador.
- **Lançamento:** NOVO PERSONAGEM envia o arquivo com SEGURADO ligado. O nome vai para `segurados.txt` no release `conteudo` **antes** do arquivo; `scripts/catalog.py` converte e lista em `held` do `catalog.json`, que o jogo só oferece com `Panel.launch` vencido (`State::settle`). `let_go` tira o nome da lista ao publicar ou abrir o Modo Adm depois do dia. A vitrine e o selo andam junto com o dia.
- **`.antigo`** no fim do nome (cópia feita fora do jogo ao trocar um arquivo) conta como LIXEIRA, igual a `.lixo`; antes aparecia em PENDENTES.
- **Segurado não é segredo:** o arquivo está no GitHub público; só não aparece no jogo.
- **Prévia:** `panel::look` aplica o rascunho só neste aparelho; o título mostra PRÉVIA: VOLTAR AO MODO ADM. `LEFT` traz de volta à mesma página, sem pedir o PIN.
- **Testar luta** (`Transition::TryFighter`): treino com o lutador, mesmo segurado, e sair volta à ficha. **Conferir golpes** (`movecheck.rs`): cada comando a três distâncias contra alguém parado, em outra thread. Um golpe que não toca quem está parado não é tratado como erro.
- **Números:** cada contagem de downloads fica em `admin-contagens.json`, uma por dia; EM ALTA compara com a de uma semana antes. O mais jogado e os erros dos jogadores precisam de servidor: não há nada disso.
- **Universos** (`adminscreen/worlds.rs`, CONTEÚDO > UNIVERSOS): criar e apagar ficam no rascunho, em `Panel.made` e `Panel.erased`; `Universes::settle` põe os criados e solta os lutadores dos apagados em OUTROS, venha o universo da lista do jogo, de `universos.txt` ou da ficha. Criar de novo um apagado devolve os lutadores dele. Apagar um que tem lutadores pergunta MANTER ou APAGAR TUDO e pede ADM digitado (`SURE`); APAGAR TUDO manda os arquivos para a lixeira na hora, menos os que trazem lutadores de outro universo. Builds até a 129 ignoram os dois campos.
- **Aparelho fora de `owner.keys`:** tirar da lista a chave que assinou o `painel.json` publicado fazia todo jogo novo recusar o painel, e o próprio Modo Adm travava ("ASSINADO POR OUTRO APARELHO"), mesmo num aparelho registrado. Agora o registrado lê esse painel (`panel::left_behind`, só no Modo Adm) e mostra PUBLICAR DE NOVO. Os jogadores continuam só aceitando chaves da lista. A chave de cada aparelho fica na pasta privada do app: desinstalar ou limpar os dados cria outra, e o código precisa ser registrado de novo.
- **Builds até a 128** ignoram dias, lançamentos e nomes de cenários: a marca vale desde a publicação até ser desligada, e o segurado só aparece depois de `let_go`. O Modo Adm delas apagaria esses campos ao publicar.
- **Conferido** por toque simulado sobre um GitHub de mentira, em 1600x720 e 1280x720: todas as áreas, lançamento agendado e no dia, envio segurado, prévia, teste e golpes. `ONLINE_VERSION` não mudou.
- **Não verificado:** no celular, e o conversor com `segurados.txt` no GitHub de verdade (só em modo `local`).

## Golpes nas arenas 3D (31/12/2026)

- **Pedido do dono:** golpes que pareciam não acertar (APK 170). A luta dele foi refeita com um medidor.
- **Largura:** `free_wide`: cada caixa de ataque acerta para o lado metade do menor lado dela, entre `HIT_SIDE` (20) e `WIDEST` (120). Vale para corpo, ajudante e projétil, nas duas arenas, também para o computador.
- **Passo no golpe:** `LUNGE` foi de 45 para 70 e, nos especiais (estado 1000 em diante), 100. Só para quem joga; o computador anda por si.
- **Afundar:** quem é posto num estado de chão que não é de apanhado (Naruto, 375) para no chão (`brawl_sinks`).
- **De propósito igual:** o Naruto parado no Rasengan gigante é do lutador (carga, voo e 150 quadros de explosão).

## Energia, apresentação, assistir e tela da build (01/01/2027)

Pedido do dono depois do APK 185.

- **Energia** (`sim/src/pad.rs`): nas arenas as habilidades não têm espera; gastam ki. `COST` = 25 % da barra no especial e 50 % no super; a ultimate pede a barra cheia. FOCO = 15 % a menos. Vale também para o computador. A, B e C que pedem ki apagam quando falta. Os custos são palpite.
- **Pular a apresentação** (`sim/src/skip.rs`), em todos os modos: START acaba com a do lutador que está na tela; no online os dois pedem (`Rule::Both`), uma vez por lutador. Nos estados 5900 a 5999 dos lutadores do BEYOND o jogador escolhe a cor com esquerda e direita e START confirma: isso não é pulado. Os avisos ficam embaixo da tela (`play.rs`, `before_line`). `ONLINE_VERSION` = `-w4`; `LAN_PROTOCOL` 10: **só joga com quem tem a mesma versão**.
- **Assistir:** replay, `--watch`, espectador e computador contra computador não desenham botões; um toque mostra START por 3 s. Nas arenas um dedo gira a câmera, dois dão zoom, dois toques voltam (`touch/glance.rs`, `World::free_watch`): a câmera emprestada não muda a luta. As arenas não são jogadas no online, então lá não há espectador 3D.
- **Tela da build** (`buildscreen.rs`, `build.toml`): refeita com o modelo e as peças do dono (`motif/build/`, folhas de 4 x 4 quadros tocadas por `BuildPage::tick`). As colunas são porcentagens da largura. O lutador parado é lido uma vez e guardado em `cache/standing`. Tocar na passiva escolhida a tira. Os ícones das passivas são do game-icons.net (CC BY 3.0) e **o crédito no rodapé da tela não pode sair** (`build.icons_by`).

## Assistir nas arenas e junção com a main (01/01/2027)

- **Modos** `FreeWatch` e `BrawlWatch`: computador contra computador, com a escolha dos dois lutadores e de um mapa 3D. TREINO › ASSISTIR abre a página `SpecialAt("watch")` (`special.rs`: luta 2D, Free Arena, Arena Brawl); as páginas das arenas também têm ASSISTIR.
- **Junção:** tudo que a main tinha só de dela entrou. O que ela fazia para esconder os mapas 3D saiu, porque aqui eles são desenhados (`for_fight`, `in_units` e os filtros do catálogo). O sorteio da ranqueada continua só com mapas 2D.
- Texto japonês novo nos dois lados: as sete `*-ja.sff` não se juntam, geram-se de novo.

## Arena: telas próprias dos servidores do Wugen (29/12/2026), etapa 1

Pedido: o servidor oficial fica como está; um servidor criado por jogador ganha entrada, tela principal e cartão próprios.

- Código: `crates/app/src/online/arena.rs` (regras, dados e ações) e os estados `State::Door` (entrada) e `State::Arena` em `online.rs`. `is_arena`: servidor que não é o oficial, não finge ser, e o tema tem as páginas (procura `id = "arena_ranked"`). Só o Strike tem; nos outros temas tudo segue como antes.
- Desenho: `crates/app/src/strikescreens/arena.toml`, que `strikegen.rs` (`with_arena`) coloca dentro do `online.toml` do Strike. O cabeçalho do arquivo lista os dados. Depois de mudar: `rugen ui-gen --theme strike --out motif/themes/strike`. Textos novos mudam as fontes japonesas de todos os temas: gere os seis e rode `rugen fontgen --roles`.
- Voltar: CÓDIGO, CRIAR SALA e TORNEIO abertos pela Arena voltam para ela (`from_arena`); fila, salas, ranking, replays, histórico e perfil também.
- O cartão usa a capa do lutador principal; vitórias e pontos vêm do servidor; sequência e rival vêm do histórico deste aparelho.
- Nomes das divisões traduzidos só dentro da Arena (`tier`).
- Senha esquecida: o protocolo não tem recuperação; a tela diz para falar com o dono (`rugen-server --reset-password`).
- Conferido com um servidor de mentira (só HTTP) em 1600x720 e 1280x720: entrar, criar, senha errada, convidado, sair, servidor fora do ar, todos os botões. Não conferido: celular, servidor de verdade, volta à Arena depois de uma luta.
- Falta (precisa do Wugen Server): etapa 2, cartão personalizável e confronto; etapa 3, XP, desafios, prêmios e código de recuperação de senha.

## Arena, etapa 2: cartão do jogador e confronto (29/12/2026)

- **Servidor** (Wugen Server 0.1.19, `patches/0014-player-card.patch`): `POST /v1/card` e `GET /v1/card/{conta}` (perfil, cartão, vitórias seguidas no ranked). Guarda só nomes de visual e de título, então cada jogador lê no próprio idioma. `crates/proto` não mudou. Servidor antigo responde "no such route": o jogo avisa que o dono precisa atualizar e usa a tela VS de sempre.
- **Jogo:** `playercard.rs` tem as listas (8 cores, 6 fundos, 5 molduras, 10 títulos) e os dados do desenho; `online/cardedit.rs` lê, edita e guarda. Um nome desconhecido vira o primeiro da lista. Item novo: acrescentar na lista, no desenho e, se for título, nos 11 idiomas.
- O editor nunca abre antes de ler o cartão do servidor (`card_here`), para não gravar por cima. PRONTO e voltar salvam. O lutador do cartão fica no aparelho (`profile.json`, `card_char`); no confronto aparece o lutador da luta.
- **Confronto:** `ui/meeting.toml` (só o Strike tem), `UiKind::Meeting`, 270 quadros. Os dois cartões são pedidos quando a partida é achada e vão em `Portrait::meeting`. Se não chegarem, a tela é a VS de sempre. A barra mostra o tempo até a luta, não um download. O placar vem do histórico do aparelho.
- **Conferido** com o rugen-server real (os 14 ajustes) e dois jogos: contas, cartões, partida rápida, revanche, ranked, fuga do adversário e volta à Arena com pontos novos. Também servidor antigo (de mentira), 1280x720 e retrato com fundo. **Não conferido:** celular, túnel, espectador e torneio.
- Falta a etapa 3: XP, desafios, prêmios que liberam itens do cartão e código de recuperação de senha.

## Arena, etapa 3: níveis, desafios, prêmios e código de recuperação (29/12/2026)

- **Servidor** (Wugen Server 0.1.21, `patches/0015-levels-and-recovery.patch`): `GET /v1/progress`, `POST /v1/account/recovery`, `POST /v1/account/recover`; `/health` leva `recovery: true` e `/v1/card/{conta}` leva `level`. O servidor calcula tudo das partidas; as regras, os desafios e os prêmios ficam em `src/progress.rs`.
- **Jogo:** `online/quests.rs` (DESAFIOS, aviso de XP ao voltar, visuais bloqueados) e `online/secret.rs` (código, ESQUECI com código, mensagens do servidor traduzidas). Estados `Quests` e `Secret`. O último XP visto fica em `profile.json` (`arena_seen`).
- **Prêmio novo:** entra em `PRIZES` no servidor, em `PRIZES` e na lista em `playercard.rs`, no desenho (`arena.toml`) e, se for título, nos 11 idiomas. Os dois lados precisam do mesmo nome.
- O código aparece logo depois de criar a conta; a senha digitada serve para pedi-lo e some em seguida. Quem já tinha conta usa PROTEGER CONTA na Arena.
- Servidor antigo: sem nível, prêmios bloqueados, e ESQUECI manda falar com o dono.
- **Wugen Server de computador:** botão "Nova senha para um jogador". O app do Android ainda não tem.
- **Conferido** com o rugen-server real e dois jogos: ranked com XP na volta, prêmios (com partidas postas no banco de teste), código errado e certo, 1600x720 e 1280x720, servidor antigo de mentira. **Não conferido:** celular, túnel, torneio, virada do dia com o jogo aberto.

## Arena, etapa 4: visual novo, molduras por elo e imagem do jogador (29/12/2026)

Pedido: a tela do servidor privado igual a uma imagem que o dono mandou, moldura do cartão que muda com o elo, imagem do jogador vista por todos, e molduras novas fáceis de lançar.

- **Molduras** (`cardframe.rs`): uma pasta em `motif/cards/` por moldura, com `frame.webp` ou `.png`. O cinza vira o metal do elo, o azul-aço vira o segundo metal, outra cor fica (`dye`, tabela `METALS`). `silver.webp` ao lado substitui o desenho naquele elo. Pasta nova entra sozinha no editor, que pagina de 9 em 9. Guia: `motif/cards/README.md`; arquivos para desenhar: `docs/molduras/`.
- **Chaves de imagem** novas nas telas: `card:<ELO>:<moldura>` (com `:s`, a miniatura, uma por quadro) e `tier:<ELO>:<arquivo do tema>` (arte cinza pintada; placa e botão).
- **Arte:** `scripts/card_art/` desenha as molduras (`frames.py`) e os ícones da Arena (`icons.py`, para `strikescreens/art/`, que o `strikegen.rs` copia para o tema). Precisa de Pillow e do Chrome. As fontes do Strike ganharam a cor 22 (título RANKED).
- **Imagem do jogador:** `cardimage.rs` (abrir, recortar em 618x576, JPEG) e `online/cardphoto.rs` (galeria, enquadrar, enviar, ler). Servidor: Wugen Server 0.1.22, `patches/0016-card-image.patch`. Só conta com usuário. O que vem do servidor só é decodificado com o tamanho certo e até 256 KB. No confronto as imagens vêm num pedido separado (`Job::Faces`): se atrasarem, o cartão sai com o lutador.
- No computador não há galeria: o jogo manda escolher pelo celular, e a imagem aparece nos dois porque é da conta. `WUGEN_ADMIN_PICTURE` serve de galeria nos testes.
- `set_mem` + `drop_stale` (`cardphoto.rs`): trocar uma imagem de `mem:` solta a textura antiga. Antes, trocar o lutador do cartão deixava a figura velha na tela.
- Textos do cartão são dados reais: título, pontos que faltam, aproveitamento no ranked, número da conta, temporada.
- Servidor sem o ajuste: tudo segue, e ESCOLHER IMAGEM avisa que o dono precisa atualizar.
- **Conferido** com o rugen-server real: escolher, enquadrar, enviar e remover; dois jogos com a imagem no confronto; elos bronze, prata, diamante e lenda (pontos postos no banco de teste); moldura nova só com a pasta; imagem inválida; 1600x720 e 1280x720; servidor antigo de mentira. **Não conferido:** celular (a galeria do Android inclusive), túnel, tempo de carga num aparelho fraco.

## Arena, etapa 5: ajustes pedidos pelo dono (30/12/2026)

- **Imagem do cartão** ocupa a janela inteira, sem desenho atrás nem sombra. O FUNDO escolhido no cartão (cor e desenho) agora é o fundo das telas do servidor: Arena, MEU CARTÃO e DESAFIOS (`GROUND` em `arena.toml`).
- **Enquadrar** virou uma página (`arena.photo.framing`): arrastar com o dedo, dois dedos ou - e + para o zoom, CENTRALIZAR, e o cartão ao lado mostra como fica. A imagem inteira fica na memória e a tela desenha só o pedaço (`crop`); o recorte só é feito em USAR. AJUSTAR reabre a imagem original, guardada no aparelho (`cartao-foto.jpg` e `.json`); em outro aparelho, reabre a que está no servidor.
- **Dois dedos:** `touch.rs` ganhou `MenuAct::Pinch`, só onde algo segue o dedo (`glides_at`). `VIEW` em `cardphoto.rs` tem de bater com o quadro em `arena.toml`.
- **Tocar no cartão** o mostra grande (`card_big`); tocar de novo ou voltar fecha. Editar é só pelo botão.
- **Cores:** RANKED roxo, CÓDIGO rosa com a chave da referência. Efeito `trace` (shader): uma luz fraca corre pela borda do RANKED.
- **Vida das ranqueadas:** era 5000, agora 1000, e o dono do servidor escolhe (Wugen Server 0.1.23, `patches/0017-ranked-life.patch`). Partida rápida continua em 5000. O jogo já obedecia às regras que o servidor manda, então jogos antigos também usam a vida nova. O log diz `online fight: ... life`.
- **Conferido** com o rugen-server real: enquadrar com o mouse, usar, reabrir o jogo e ajustar, fundos, cartão grande, 1600x720 e 1280x720; duas ranqueadas de verdade (vida 1000 e 3500) e uma rápida (5000). Pinça só em teste automático. **Não conferido:** celular.

## Ranqueada rápida nos servidores privados (30/12/2026)

Pedido do dono: só escolher o lutador, esperar o outro, ver os cartões e lutar, sem demora.

- **Fluxo** (`Mx.brisk`: ranked na Arena, fora do modo automático): a seleção abre no último lutador usado; escolher leva direto à página dos cartões (`UiKind::Meeting`), que fica até a luta. A tela ONLINE segue viva por baixo (`parked_online`, `Game::arrange_match`, `OnlineScreen::brisk_tick`). O cenário é sorteado entre os instalados de até 8 MB. O jogo confirma sozinho só se o servidor disser que é justo (`confirms_itself`); o resto volta à tela antiga, com MUDAR LUTADOR e SAIR. Voltar durante a espera também leva a ela.
- **Cópia sem perguntar:** lutador que a regra não aceita vai como (ON) (`FightRules::copies_unasked`).
- **Arquivos** (vale para toda partida online): o que é do catálogo vem do catálogo; a cópia (ON)/(EQ) do outro é montada aqui a partir do original (`Twin`, `Library::copy_of`) e só vale com a mesma impressão digital. Falhou: vem do servidor, como antes.
- **Carregar junto:** a ligação com o outro jogador e a leitura dos arquivos acontecem atrás dos cartões (`play::link_ahead`, `Game::start_ahead` e `finish_ahead`).
- **Oponente que sai** enquanto se escolhe: a seleção fecha e avisa.
- **Servidor 0.1.24** (`patches/0018-quicker-ranked.patch`): fila mais aberta, `/v1/bring` (envio adiantado) e início sem as cópias no servidor quando os dois jogos dizem `checked`. Nesse caso quem confere o lutador do outro é cada jogo, e não o servidor. Fila mais aberta quer dizer oponente com ping ou pontos mais distantes.
- **Medido** (dois jogos no mesmo aparelho, túnel de mentira, mesmos lutadores instalados): da entrada na fila à luta, 13 s; antes, 30 s só de fila e mais de 39 s depois dela sem começar.
- **Conferido** com o rugen-server real: regra oficial e Livre, voltar, oponente que sai, partida rápida, jogo novo com servidor antigo e com jogo antigo. **Não conferido:** celular, túnel de verdade, regra Equilibrado, salas e torneio.

## Busca "jump force" (30/12/2026)

Digitar "jump force" (ou "jump force zoro") na busca da seleção mostra só os
personagens do repositório Wugen-Jump-Force. Só nos modos offline: ficam fora
do online, da rede local e dos sorteios da CPU. Vêm em zip e viram `.rgc` em
`jumpforce/`, com id `jf-...`. A lista é `jumpforce.json`, no release `lista`
daquele repositório (`WUGEN_EXTRAS` troca o endereço para testar).

Falta: publicar a lista (depois do teste dos 1616, `testar.yml` de lá) e o
bloqueio no online por impressão digital, para quem puser o arquivo em `chars/`.

**A lista (30/12/2026, segunda parte):** `lista` publicada com 1528 personagens
testados e retratos. Buscar "jump force" ABRE a lista (`Roster::apart`, e o mesmo
em `catalogscreen.rs` e `adminscreen.rs`): apagar o nome não sai dela, o que se
digita depois procura lá dentro. Sai-se pelo botão JUMP FORCE da seleção (ou
TODOS nos outros temas), por uma aba ou Voltar no CATÁLOGO, por SAIR DA LISTA no
Modo Adm. No CATÁLOGO não há BAIXAR TUDO (dezenas de GB); no Modo Adm é só para
ver, porque os arquivos não são do Wugen-conteudo.

**Bloqueio no online (30/12/2026, terceira parte):** `offline_only.rs`. Quem é
da lista é reconhecido pelo começo da impressão digital, com qualquer nome:
`offline_only.txt` vai no jogo e um mais novo vem do release `lista` ao abrir o
ONLINE (`WUGEN_OFFLINE_ONLY` troca o endereço). Recusa em toda partida com outra
pessoa: a própria escolha (`prepare_pick`), a do adversário antes de confirmar e
de baixar (`advance`; a cópia ON/EQ, quando chega) e a rede local (`lan.rs`,
`lanfiles.rs`). O que é do catálogo nunca é recusado. Limites: personagem editado
tem outra impressão (só a regra `catalog` o barra) e duas versões antigas do jogo
entre si não recusam. Conferido com o rugen-server real na regra Livre. A lista
está com 1613 personagens.

## Mapas 3D separados (30/12/2026)

**Vale de antes de 01/01/2027, quando o `modo-3d` entrou na main.** Hoje os 3D são desenhados e listados nos modos 3D e no catálogo; só a pasta e o sorteio continuam assim.

Os mapas 3D do catálogo (87, `[BGdef] model`) só têm fundo no `modo-3d`; aqui
apareciam como uma cor lisa, e a ranqueada rápida os sorteava.

- **Pasta própria:** `stages3d/`. Ao abrir, `Library::part_stages` leva para lá os
  que acha em `stages/` (nunca escreve por cima). Aqui ninguém lista essa pasta;
  só um replay ou `--stage` a procura pelo nome. O `modo-3d` lê as duas.
- **Listas:** o CATÁLOGO e a escolha de cenário não oferecem os 3D (`stage3d.rs`
  tem os ids; o que está no aparelho é visto pelo def). No Modo Adm continuam.
- **Sorteio da ranqueada** (`drawn_stage`): 2D, sem `[Arena]`, até 8 MB, mais os
  cenários que vêm com o jogo.
- **Adversário com mapa 3D:** a luta é a mesma, e o fundo desenhado é o Ink Dojo
  (`StageVisual::for_fight`, só imagem).

## Objetos do Arena Brawl (01/01/2027)

`crates/sim/src/props.rs` (regras) e `crates/app/src/props.rs` (desenho), no
espírito do `arenaprops` do BEYOND, com peças nossas. Chave `brawl_props`
(ARENA BRAWL › MECÂNICAS), ligada de fábrica; `Wild::props` é falso nos replays
antigos.

- **O que há:** 8 por round (pedra, caixa, barril, pilar) em chão plano perto do
  centro; outro cai do céu 8 s depois de um quebrar. A sorte sai de `items.seed`
  e do número do round, nunca de `World::rng`.
- **Comandos:** A pega (perto do objeto, inimigo a mais de 70) e A arremessa;
  defesa ou apanhar solta. O botão A mostra PEGAR/JOGAR (`PadView::takes/throws`).
- **Golpes:** racham pedra e pilar, chutam caixa e barril; quem é arremessado
  contra um objeto o quebra e perde 60; o barril explode e deixa fogo.
- **Ordem:** `props_step` roda depois de `hit_detection`, que zera `gethit`: antes
  dela os acertos se perdiam.

### Chão e peças do mapa que quebram

`crates/sim/src/ruin.rs` (regras), `ground.rs` (`find_things`, `dig`,
`clear_thing`), `crates/app/src/ruin.rs` (corta e dobra os triângulos). Mesma
chave `brawl_props`, agora OBJETOS E DESTRUIÇÃO.

- **Crateras:** queda forte, super em quem está no chão, barril e pedra
  arremessada. No máximo 24 por luta; menores ou nenhuma em ladeira.
- **Peças:** pedaços soltos do modelo até 210 x 420, com chão por baixo; aguentam
  `tough` golpes. Jogar o inimigo ou explodir um barril vale 4. As grandes deixam
  uma pedra para arremessar. Modelos acima de 400 mil triângulos não têm peças.
- **Duração:** até o fim da luta, entre os rounds também.

### Dois contra dois nas arenas (02/01/2027), ramo `modo-3d`

Etapa 1 de 4 do pedido "3D online e 2x2" (1: offline; 2: arena 1x1 online; 3: dois
humanos contra duas CPUs online; 4: quatro humanos). Só a 1 está feita.

- Entrada: ESPECIAIS, Free Arena ou Arena Brawl, cartão 2 CONTRA 2 (`special::duo`):
  é o Simul de sempre (`TeamMode::Simul`, 2 por lado) num chão livre. Pela linha de
  comando: `--free|--brawl --team1 simul:x --team2 simul:y`.
- `sim/src/foes.rs`: cada um tem um alvo (`Aim`, em `Walker`); `nearest_enemy` o
  devolve, e com ele a mira, a câmera e os gatilhos P2. É o mais perto (troca só
  quando outro está a 70 % da distância, nunca no meio de um golpe); o jogador troca com ALVO
  (`Buttons::f`, bit 13) ou DEFESA + PULO, e fica com ele até cair.
- O lado perde quando os dois caem (`team_ko`; fora das arenas continua a regra do
  Simul). Caído não entra na câmera enquanto o parceiro luta.
- Barras do Strike: a grande é `World::shown_leader` (o jogador, e quem está na mira).
- Online: a câmera ainda é uma só e o direcional anda conforme ela.

### 2 CONTRA 2 depois do primeiro teste (02/01/2027)

- A câmera fica com o lutador do jogador e, se couber, o inimigo que ele enfrenta (`foes_picture`, `CLOSE`, `OWN` em `free.rs`); os outros viram setas na borda.
- Uma pausa dramática prende só quem a fez e o adversário dele (`halts`), por no máximo `SHORT` ticks; zoom e tela escura não valem no 2x2. Medido em CI: o jogador ficava parado em 8 a 10% da luta, agora 2 a 3%.
- O próprio lutador tem anel verde cheio no chão, barra e seta verdes; parceiro azul, inimigo mirado vermelho (`elements::rings`, `draw_foes`).
- O registro do celular (`logs/rugen.log`) passa a ter uma linha de FPS a cada 600 quadros de luta.

### Arenas 3D nas salas online (02/01/2027), ramo `modo-3d`

Etapas 2 e 3 feitas (1 contra 1; os dois jogadores contra duas CPUs). Falta a 4 (quatro
humanos): a simulação, a rede (`Seats`, `RelaySocket::set_players`) e o registro já
aceitam quatro; faltam os quatro lugares no servidor e a escolha de time na sala.

- Modo da sala: `classic+free1|brawl1|free2|brawl2` (`Rules::arena`). Só aparece se o
  servidor responde `arenas` em `/health` (remendo `0020` do Wugen-Server, ramo
  `arenas-online`, 0.1.26).
- `sim/src/seat.rs`: a fita continua com 16 bits por jogador. Nos primeiros 40 passos
  (`OPENING`) ela leva a build e os ajustes; depois, os bits 14 e 15 dizem como a câmera de
  cada um girou, e o direcional de cada um anda conforme a própria câmera. A câmera do
  aparelho (`own_cam`) fica fora da simulação.
- Contra CPUs cada lado leva um time de dois: o seu e um rival. `play::room_sides` põe os
  dois jogadores no lado 1 (lutadores 0 e 2).
- Quem sai (todas as direções juntas, `seat::gone`) vira CPU e a luta continua
  (`Rules::goes_on`); quem sai não informa resultado.
- Nessas lutas vale `colours`: dois lutadores iguais nunca usam a mesma cor. A escolha de
  cor dos lutadores do BEYOND continua, e cada jogador confirma com START (sem ele, 30 s).
- Versão online `-w5`: não luta com quem está na `-w4`.

### Conferência do catálogo: 304 mapas 2D e 495 lutadores (02/01/2027)

- Rodada no GitHub (ramo temporário `confere-catalogo`): cada mapa com uma luta andando até as duas pontas, cada lutador com `rugen moves` e uma luta da CPU. Nenhum trava nem fecha o jogo.
- `[StageInfo] zoffsetlink` era ignorado: o chão ficava fora do lugar e os lutadores sumiam da tela (`Stage::floor_link`).
- A tela e os lutadores param onde o desenho do mapa acaba (`World::picture_ends`, `held_view`): de 39 mapas com faixa preta ou rosa nas pontas sobraram 5, quatro deles escuros por desenho.
- Fundo que rola na vertical e piso em perspectiva não somem mais depois de um tempo; `debugbg` não pinta mais de rosa.
- Valentine_Mansion, WHP-Egypt e T2DevilKaz continuam com partes pretas: o autor os desenhou para tela estreita.
- A simulação mudou: `ONLINE_VERSION` w6.

### Golpes que nunca acabavam: Mai, Kaido, Broly e Yugi (02/01/2027)

- Erros no texto dos próprios lutadores, consertados na leitura (`sim/src/mended.rs`): os arquivos do catálogo não mudam e ninguém baixa de novo. Cada conserto vale só no estado que nomeia e só se as linhas forem exatamente aquelas.
- Mai (1200): `AnimElem = 9 > 0` sem vírgula. Kaido (1333): soltar a carga só valia para a CPU. Broly (1202): corrida sem velocidade quando o golpe acerta antes da arrancada. Yugi (1500, 1501, 1505): sem cartas, o contador ficava negativo e o ataque repetia.
- A ficha que o servidor confere (`rugen-fair`) lê o texto original e não muda. `ONLINE_VERSION` w7.
