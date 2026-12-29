# Product

<!-- impeccable:product-schema 1 -->

Fonte: BRIEF.md do dono. Não houve entrevista; o que está marcado como (inferido) precisa de confirmação.

## Platform

android

## Stack
Rust na maior parte: interface desenhada pelo Native Shell (`nsh/`), núcleo, sincronização e cliente ADB próprios, com uma camada Kotlin fina para o que só o Android oferece. A 1.x, com Tauri e Leptos, ainda está no repositório e será removida. O protótipo em HTML fica em `design/`.

## Users
Uma pessoa com dois celulares Android e os mesmos jogos nos dois. Uso rápido: jogou em um, quer continuar no outro.

## Product Purpose
Levar saves de jogos de um celular ao outro, com backup antes de cada substituição. Hoje: Terraria, Stardew Valley e TheoTown. Outros jogos entram por uma descrição em dados, depois de conferidos em um celular real; a lista em estudo está no README.

## Positioning
Transferência direta por Wi-Fi entre os dois aparelhos, sem servidor nosso, sem conta e sem root. O Google Drive é opcional, para quem quer uma cópia fora dos celulares.

## Capabilities and Constraints
- Acesso a Android/data sem outro app: o Heimdall se conecta à Depuração por Wi-Fi do próprio celular. O preparo tem três etapas e se faz uma vez em cada aparelho.
- A Depuração por Wi-Fi exige uma rede Wi-Fi e pode desligar sozinha. Depois de pareado, o Heimdall tenta ligar de novo sozinho; como isso muda um ajuste do celular, o app avisa antes.
- O código do pareamento é digitado em uma notificação do Heimdall, porque a janela do Android que o mostra fecha se a pessoa sair dela.
- Backups em Documentos/Heimdall: continuam no celular se o app for desinstalado.
- Pareamento por QR code. Jogo fechado durante a cópia. Conflito é decidido pela pessoa; o app não mescla.
- Terraria: personagem com nome, dificuldade e tempo jogado; mundo com nome, tamanho em blocos, modo, datas e número de salvamentos. Stardew Valley: fazendeiro, fazenda, dia, estação, ano, dinheiro e tempo jogado. TheoTown: região, cidades e habitantes.
- Google Drive: pasta própria do app, sem cifra nossa. O envio depois de jogar vem desligado; trazer sempre pede um toque.
- Ler e gravar os saves via ADB funcionou em aparelho real com Android 17, e os dois jogos abriram e salvaram por cima do arquivo regravado. A 3.1.0 foi conferida em celulares reais: restaurar nos três jogos, sincronizar entre dois celulares, enviar ao Google Drive e trazer de volta.
- A interface precisa ser entendida de relance; o detalhamento fica a um toque.
- O app precisa estar aberto nos dois celulares para começar a cópia. São guardados 10 backups por save.
- Com a permissão da pessoa, o app deixa os saves conferidos e comprimidos enquanto está fechado. Esse trabalho nunca substitui um save. Com outra permissão, ele deixa a versão nova no outro celular, onde ela espera um toque.

## Evidence on Hand
Todos os nomes, datas e números do protótipo são inventados. Sem logotipos nem artes dos jogos.

## Accessibility & Inclusion
Alvos de 48dp, fonte ampliada, TalkBack, movimento reduzido, claro e escuro.
