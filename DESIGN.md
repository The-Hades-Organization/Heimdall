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

O painel na base é a peça que guia a tela. Ele tem um título, a próxima ação e, só quando muda a decisão, uma frase curta de apoio. Tile, widget e notificação leem a mesma frase e a mesma ação de uma só função de estado.

### Texto de relance

Principal, preparo, pareamento, progresso e avisos são telas de passagem: uma mensagem e no máximo uma frase de apoio. O que já está no título, no botão, no ícone ou na lista não se repete. A explicação longa mora a um toque: na comparação, em "Como fazer" e "Como resolver", e nos backups. O corte nunca remove qual save será substituído, a direção, a existência do backup nem a saída de uma falha. O rótulo do TalkBack pode dizer mais que o texto visível.

### Vocabulário

| Termo | Uso |
|---|---|
| Enviar, Enviando, Enviado | deste celular para o outro |
| Receber, Recebendo, Recebido | do outro para este |
| Igual | a mesma versão nos dois |
| Escolher versão | mudou nos dois |
| Não chegou | a cópia falhou |
| Vira backup | a versão que será substituída |
| Mais novo | salvo por último |
| O save está certo | a pessoa conferiu no jogo um save que uma restauração deixou pela metade; o Heimdall guarda uma cópia e tira o aviso |
| Parear com código | o Heimdall com o Android deste celular |
| Parear este celular | o mesmo, de novo, a partir do painel. "Parear" com QR é sempre com o outro celular |

## Colors

Os valores acima são um exemplo: papel de parede Mata, tema claro. No app, tudo vem de `dynamicLightColorScheme` e `dynamicDarkColorScheme`; nenhum hex entra no código. O protótipo gera os papéis com `material-color-utilities` (TonalSpot) para três papéis de parede.

A cor do painel responde a uma pergunta: há algo a fazer?

- `primaryContainer`: há saves a levar, ou a cópia está em curso.
- `tertiaryContainer`: a pessoa precisa resolver algo (conflito, celular sem acesso aos saves, jogo aberto).
- `errorContainer`: só quando uma cópia falhou.
- `surfaceContainerHighest`: nada a decidir (tudo igual, procurando, fora de alcance).

O matiz muda com o papel de parede, então a cor nunca informa sozinha. O texto e o ícone dizem o mesmo.

## Typography

Roboto do sistema, pelos papéis do Material. O protótipo embute Roboto Flex (licença OFL). `headlineMedium` pertence ao painel e à tela de preparo; as outras telas usam `titleLarge`. Nome do jogo em `titleMedium`, nome do save em `bodyLarge`, estado em `labelLarge` e data em `bodyMedium`. Números usam algarismos tabulares. A fonte ampliada segue a escala não linear do Android 14 em diante.

## Layout

- Fundo `surfaceContainer`, itens `surfaceBright`, margem lateral de 16dp.
- Lista rola; o painel fica fixo na base, na altura do polegar, com no máximo 72% da tela.
- O nome do jogo e o do save ficam na mesma coluna; marcador e ícone ficam na coluna da esquerda.
- Fonte a partir de 130%: a ação dos backups desce para a linha de baixo, a comparação vira uma coluna, o texto do painel rola e o botão continua visível.
- Largura a partir de 600dp: lista à esquerda, painel à direita. As outras telas param em 640dp.

## Elevation & Depth

Só elevação tonal. Sombra apenas em menu e snackbar.

## Shapes

Listas segmentadas: 20dp por fora, 4dp entre itens, 2dp de vão. Painel com 32dp no topo, folhas e diálogos com 28dp. Botões mudam de 28dp para 16dp ao toque. `MaterialShapes.Cookie9Sided` aparece em dois momentos: procurando e concluído.

## Components

| Peça | Compose |
|---|---|
| Barra | `TopAppBar` com título e subtítulo |
| Grupo de jogo | cabeçalho clicável com marcador, nome e seta; `AnimatedVisibility` na lista. Minimizado, mostra o resumo ("1 para escolher, 1 para receber"); a escolha fica guardada na pasta privada |
| Save | `ListItem` com o estado sob o nome e o ícone de comparar no fim. A linha inteira é um só alvo |
| Backups | os mesmos grupos de jogo da principal, com memória própria do que está fechado; dentro, um título por dia (Hoje, Ontem, depois cada dia) e `ListItem` com save, hora, progresso e "Restaurar". Quem vem dos detalhes de um save cai no backup mais recente dele, em `secondaryContainer` |
| Fechar o jogo | diálogo aberto a partir da recusa: avisa que o que não foi salvo se perde. Se o jogo não fechar, "Abrir informações do jogo" leva à tela do Android. Só dentro do app, nunca por atalho ou widget |
| Painel | `Surface` no `bottomBar` do `Scaffold`; `AnimatedContent` por estado |
| Progresso | `LinearWavyProgressIndicator` |
| Comparação | uma `ModalBottomSheet` para qualquer save: a consequência em uma frase, só o que difere lado a lado, "Mais novo", "Vira backup" e, embaixo, o que é igual. No conflito, os lados viram um grupo de rádio |
| Parear | `ButtonGroup` conectado, QR sempre preto no branco |
| Preparo | barra com um trecho por etapa (Opções do desenvolvedor, Depuração por Wi-Fi, Parear com código) e lista de passos; só o atual abre e tem botão. Esperando o código, a etapa 3 mostra a ilustração da notificação sobre a janela do Android e três passos curtos |
| Backups, rodapé | uma nota diz onde ficam (Documentos/Heimdall) e que sobrevivem à desinstalação |
| Atalhos e widgets | folha com o tile e, abaixo, os seis widgets em três conjuntos: "Um que se adapta", "Um para cada uso" e "Save por save". Cada um tem miniatura com saves de exemplo, nome igual ao da lista do Android, uma linha de apoio e "Adicionar" ("Adicionar outro" quando já há um). A miniatura é só visual; o TalkBack lê nome e apoio. A folha nunca esconde um widget: todos estão também na lista do Android |
| Com o app fechado | folha aberta pelo menu, com um interruptor (`Switch`) por permissão e uma frase de apoio. O segundo, "Mandar para o outro celular", só aparece com o primeiro ligado e diz que tenta de vez em quando e que o Heimdall precisa estar aberto lá. A frase do primeiro é a que diz que o app só prepara, liga a Depuração por Wi-Fi e a deixa ligada. Se o Android recusou, um aviso em `tertiaryContainer`, com ícone, diz o motivo e o que fazer. Desligado por padrão. A linha inteira é o alvo |
| Versão que chegou | nota no alto da tela inicial, uma por save: o que chegou e de quem, o que acontece se usar e dois botões de texto, "Usar esta versão" e "Descartar". Nada é trocado sem o toque. Uma falha aparece em `errorContainer`, com ícone, acima do apoio, que continua dizendo o que acontece se usar. Se a versão não pode ser usada agora, a nota diz por quê e só oferece "Descartar" |
| Widgets | uma cor por estado, a mesma do painel, e a hora da comparação, quando já houve uma. Fonte a partir de 150%: some o ícone e o que é apoio; ficam o estado e a hora |
| Fora do app | `TileService`, widget em `RemoteViews`, `Notification.ProgressStyle` com um segmento por save. O atalho abre o app, que compara e só copia sozinho se não houver pergunta. Sem "Parar": a cópia não é interrompida no meio |

### Celular pareado que não responde

Quem já pareou nunca volta ao começo do preparo. A causa muda o título e o botão, com o mesmo texto no painel e nos backups:

| Causa | Título | Ação principal |
|---|---|---|
| Fora do Wi-Fi | Este celular está sem Wi-Fi | Tentar de novo (voltar ao app também verifica) |
| Depuração por Wi-Fi desligada e o app não conseguiu ligar | A Depuração por Wi-Fi está desligada | Abrir a Depuração |
| Sem resposta, provável pareamento esquecido | O acesso aos saves parou | Parear este celular; ao lado, Tentar de novo |

A última leitura continua na lista, com o aviso de que é antiga. No preparo, o título vira "Recuperar o acesso" e só a etapa em falta reabre. Com as Opções do desenvolvedor desligadas, o preparo abre na etapa 1.

O app diz em uma frase que liga a Depuração por Wi-Fi sozinho, na etapa 3, antes de a pessoa parear, e de novo em "Como fazer".

### Ícones

Material Symbols Rounded, peso 500. Uma ação tem sempre o mesmo ícone.

| Ação | Ícone |
|---|---|
| Sincronizar, tentar de novo | `sync` |
| Enviar, receber | `upload`, `download` |
| Comparar, ver detalhes | `splitscreen_left` |
| Escolher versão | `call_split` |
| Procurar ou verificar de novo | `refresh` |
| Parar, fechar o jogo | `stop` |
| Já fechei, manter, o save está certo | `check` |
| Abrir outro app ou tela do sistema | `open_in_new` |
| Backups, vira backup | `history` |
| Restaurar | `settings_backup_restore` |
| Como fazer, como resolver | `help` |
| Parear | `qr_code_2` |
| Adicionar atalho | `add` |
| Com o app fechado | `schedule` |
| Parear com código | `key` |

Botão principal sempre tem texto. Ícone sozinho só na barra superior, com rótulo. Cancelar, Negar, snackbar e ações de notificação ficam só com texto; o Android não mostra ícone nas ações de notificação.

### Ícone do app

Travessia: dois celulares, a ponte entre eles e o save, formando um H. As camadas ficam em `assets/icon/`: `foreground.svg` e `background.svg` (ícone adaptativo, 108x108), `monochrome.svg` (ícone temático) e `notification-24.svg` (notificação, tile e widget). O Native Shell só aceita PNG: `nsh/icon/` tem a frente e a versão temática desenhadas em 432x432 com `rsvg-convert`, e a cor do fundo fica no `nsh.json`. O protótipo usa a versão de 24.

### Ícone dos jogos

No app, o ícone vem do sistema: `PackageManager.getApplicationIcon` do jogo instalado, em 40dp. Os dois marcadores coloridos do protótipo (campo arado, camadas do solo) são substitutos desenhados aqui; não vão para o app e não imitam os logotipos. Com o jogo não instalado, aparece `videogame_asset` em um círculo neutro.

### Movimento

- Preparo: o trecho da etapa concluída se preenche em 550 ms, o visto entra logo depois e a próxima etapa abre. Na última, os trechos se unem em uma barra só. Se uma etapa for desfeita, só o trecho dela esvazia, e o TalkBack anuncia qual foi.
- Grupo de jogo abre e fecha com uma mola de 300 ms. A folha entra com a mola do Native Shell.
- Esperar o código não tem animação além do indicador circular. O foco vai para as instruções quando a espera começa e para o próximo botão quando ela termina.
- Com movimento reduzido nada se desloca: os trechos mudam por opacidade em 150 ms.

## Do's and Don'ts

- Faça: um estado novo é uma frase nova no painel, não uma tela nova.
- Faça: dizer o que ficou a salvo em toda falha e em toda substituição.
- Não: ação principal fora do painel ou da base da folha.
- Faça: mostrar pendência, conflito e falha no cabeçalho de um jogo minimizado.
- Não: cor fixa, logotipo ou arte dos jogos embutidos.
- Não: resolver excesso de texto com fonte menor ou contraste mais fraco.
- Não: escolher uma versão pela pessoa, nem sugerir qual é a certa.
- Não: mostrar do Terraria mais que nome, datas, tempo jogado, dificuldade, modo, tamanho do mundo e número de salvamentos.
