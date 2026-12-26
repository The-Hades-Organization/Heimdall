---
name: Heimdall, nativo
description: Material 3 com cor dinâmica; um painel na base diz o estado e guarda a próxima ação.
colors:
  primary: "#196b52"
  on-primary: "#ffffff"
  primary-container: "#a5f2d3"
  on-primary-container: "#00513c"
  secondary-container: "#cee9db"
  on-secondary-container: "#354c42"
  tertiary: "#3f6375"
  tertiary-container: "#c2e8fd"
  on-tertiary-container: "#264b5c"
  error: "#ba1a1a"
  error-container: "#ffdad6"
  on-error-container: "#93000a"
  surface-container: "#e9efea"
  surface-container-highest: "#dee4df"
  surface-bright: "#f5fbf6"
  on-surface: "#171d1a"
  on-surface-variant: "#404944"
typography:
  headline: { fontFamily: "Roboto Flex, Roboto, sans-serif", fontSize: "28px", fontWeight: 560, lineHeight: 1.22, letterSpacing: "-0.01em" }
  title: { fontFamily: "Roboto Flex, Roboto, sans-serif", fontSize: "22px", fontWeight: 480, lineHeight: 1.27 }
  body: { fontFamily: "Roboto Flex, Roboto, sans-serif", fontSize: "16px", fontWeight: 400, lineHeight: 1.5 }
  body-support: { fontFamily: "Roboto Flex, Roboto, sans-serif", fontSize: "14px", fontWeight: 400, lineHeight: 1.43 }
  label: { fontFamily: "Roboto Flex, Roboto, sans-serif", fontSize: "14px", fontWeight: 600, lineHeight: 1.43 }
rounded: { item: "4px", list: "20px", sheet: "28px", pane: "32px" }
spacing: { segment: "2px", inner: "16px", pane: "24px" }
components:
  estado: { backgroundColor: "{colors.primary-container}", textColor: "{colors.on-primary-container}", rounded: "{rounded.pane}", padding: "24px" }
  botao-principal: { backgroundColor: "{colors.primary}", textColor: "{colors.on-primary}", rounded: "28px", height: "56px" }
  item-lista: { backgroundColor: "{colors.surface-bright}", textColor: "{colors.on-surface}", rounded: "{rounded.item}", height: "72px" }
---

# Design System: Heimdall, nativo

## Overview

O app parece parte do Android. A pessoa abre, lê uma frase, toca em um botão e larga o celular. São quatro telas (principal, preparo, parear, backups), duas folhas e um diálogo. Todo o resto é estado da principal.

O painel na base é a única peça composta. Ele sempre tem título, uma linha de explicação e a próxima ação. Tile, widget e notificação leem a mesma frase e a mesma ação de uma só função de estado.

## Colors

Os valores acima são um exemplo: papel de parede Mata, tema claro. No app, tudo vem de `dynamicLightColorScheme` e `dynamicDarkColorScheme`; nenhum hex entra no código. O protótipo gera os papéis com `material-color-utilities` (TonalSpot) para três papéis de parede.

A cor do painel responde a uma pergunta: há algo a fazer?

- `primaryContainer`: há saves a levar, ou a cópia está em curso.
- `tertiaryContainer`: a pessoa precisa resolver algo (conflito, Shizuku parado, jogo aberto).
- `errorContainer`: só quando uma cópia falhou.
- `surfaceContainerHighest`: nada a decidir (tudo igual, procurando, fora de alcance).

O matiz muda com o papel de parede, então a cor nunca informa sozinha. O texto e o ícone dizem o mesmo.

## Typography

Roboto do sistema, pelos papéis do Material. O protótipo embute Roboto Flex (licença OFL). `headlineMedium` pertence ao painel e à tela de preparo; as outras telas usam `titleLarge`. Números usam algarismos tabulares. A fonte ampliada segue a escala não linear do Android 14 em diante.

## Layout

- Fundo `surfaceContainer`, itens `surfaceBright`, margem lateral de 16dp.
- Lista rola; o painel fica fixo na base, na altura do polegar, com no máximo 72% da tela.
- Fonte a partir de 130%: o estado do item desce para a linha de baixo, a comparação vira uma coluna, o texto do painel rola e o botão continua visível.
- Largura a partir de 600dp: lista à esquerda, painel à direita. As outras telas param em 640dp.

## Elevation & Depth

Só elevação tonal. Sombra apenas em menu e snackbar.

## Shapes

Listas segmentadas: 20dp por fora, 4dp entre itens, 2dp de vão. Painel com 32dp no topo, folhas e diálogos com 28dp. Botões mudam de 28dp para 16dp ao toque. `MaterialShapes.Cookie9Sided` aparece em dois momentos: procurando e concluído.

## Components

| Peça | Compose |
|---|---|
| Barra | `TopAppBar` com título e subtítulo |
| Saves e backups | `ListItem` segmentado, com o estado no fim: Vai, Vem, Igual, Escolher |
| Painel | `Surface` no `bottomBar` do `Scaffold`; `AnimatedContent` por estado |
| Progresso | `LinearWavyProgressIndicator` |
| Detalhe e conflito | a mesma `ModalBottomSheet`; no conflito os lados viram um grupo de rádio |
| Parear | `ButtonGroup` conectado, QR sempre preto no branco |
| Preparo | lista de passos; só o atual abre e tem botão |
| Fora do app | `TileService`, widget em Glance, `Notification.ProgressStyle` com um segmento por save |

Movimento: troca de estado em 300 ms, folha em 350 ms, a forma gira uma vez ao concluir. Com movimento reduzido, tudo troca na hora.

## Do's and Don'ts

- Faça: um estado novo é uma frase nova no painel, não uma tela nova.
- Faça: dizer o que ficou a salvo em toda falha e em toda substituição.
- Não: ação principal fora do painel ou da base da folha.
- Não: cor fixa, logotipo ou arte dos jogos.
- Não: escolher uma versão pela pessoa, nem sugerir qual é a certa.
- Não: mostrar do Terraria mais que nome, datas, tempo jogado, dificuldade, modo, tamanho do mundo e número de salvamentos.
