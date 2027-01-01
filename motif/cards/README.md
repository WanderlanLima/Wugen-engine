# Molduras do cartão do jogador

Cada pasta aqui é uma moldura. Pasta nova = moldura nova no jogo, sem mexer em código.

## Criar uma

1. Crie uma pasta com o nome da moldura: só `a-z`, `0-9` e `_`, até 24 letras (ex.: `dragao_negro`).
2. Ponha nela um `frame.webp` ou `frame.png`, com fundo transparente, em pé, na proporção 250 x 416.
   O tamanho recomendado para desenhar é **750 x 1248**.
3. Gere uma versão nova do jogo. A moldura aparece em MEU CARTÃO, depois das que já existem.

Comece pelos arquivos de `docs/molduras/`:

- `base.png`: a moldura simples, pronta para pintar por cima;
- `modelo.png`: onde o jogo escreve cada coisa e onde fica a imagem.

Deixe **transparente** a janela da imagem (de 66,240 a 684,816 em 750 x 1248). Onde a moldura for
transparente em volta dela, aparece a cor que o jogador escolheu.

## A cor do elo

O mesmo desenho serve para os 7 elos. O jogo troca só duas famílias de cor:

| Você pinta | Vira |
| --- | --- |
| cinza (do preto ao branco) | o metal do elo: prata, ouro... |
| azul-aço, como `#6666ff` (claro) e `#2c2c70` (escuro) | o segundo metal: ouro na prata, vermelho no ouro... |
| qualquer outra cor (vermelho, verde...) | fica como está |

Se um elo merecer um desenho só dele, ponha ao lado `tin`, `bronze`, `silver`, `gold`, `platinum`,
`diamond` ou `legend` (`.webp` ou `.png`). Esse aparece como foi desenhado, sem troca de cor.

## Bom saber

- Quem tem um jogo mais antigo, sem a pasta, vê a moldura simples no lugar.
- Uma moldura nova é livre para todos. As que são prêmio (`steel`, `blades`, `storm`, `crown`) são
  decididas pelo servidor.
- Não mude o nome de uma pasta já lançada: os cartões guardam esse nome.
- As cores dos elos ficam em `crates/app/src/cardframe.rs` (`METALS`).
