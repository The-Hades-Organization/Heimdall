# Product

<!-- impeccable:product-schema 1 -->

Fonte: BRIEF.md do dono. Não houve entrevista; o que está marcado como (inferido) precisa de confirmação.

## Platform

android

## Stack
Kotlin e Jetpack Compose (provável). Este diretório contém só um protótipo em HTML.

## Users
Uma pessoa com dois celulares Android e os mesmos jogos nos dois. Uso rápido: jogou em um, quer continuar no outro.

## Product Purpose
Levar os saves de Terraria e Stardew Valley de um celular ao outro, com backup antes de cada substituição.

## Positioning
Transferência direta por Wi-Fi entre os dois aparelhos, sem servidor, sem conta e sem root.

## Capabilities and Constraints
- Acesso a Android/data pelo Shizuku, que normalmente precisa ser iniciado de novo após reiniciar o celular.
- Pareamento por QR code. Jogo fechado durante a cópia. Conflito é decidido pela pessoa; o app não mescla.
- Terraria: personagem com nome, dificuldade e tempo jogado; mundo com nome, tamanho em blocos, modo, datas e número de salvamentos. Stardew Valley: fazendeiro, fazenda, dia, estação, ano, dinheiro e tempo jogado.
- Ler e gravar os saves via ADB funcionou em aparelho real com Android 17. Falta confirmar se o jogo salva por cima do arquivo regravado.
- A interface precisa ser entendida de relance; o detalhamento fica a um toque.
- Em aberto: se o outro celular precisa estar com o app aberto; quantos backups guardar.

## Evidence on Hand
Todos os nomes, datas e números do protótipo são inventados. Sem logotipos nem artes dos jogos.

## Accessibility & Inclusion
Alvos de 48dp, fonte ampliada, TalkBack, movimento reduzido, claro e escuro.
