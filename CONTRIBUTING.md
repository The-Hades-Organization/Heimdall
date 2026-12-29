# Contributing to Heimdall

**English** · [Português (Brasil)](#contribuindo-com-o-heimdall)

Issues and pull requests are welcome in English or Brazilian Portuguese.

## Before you start

- **Bug:** open an issue with the version of Heimdall, the phone, the Android version, the game and its version, and what you did.
- **Game:** use the game suggestion form. The README lists the ones being studied.
- **Feature or change of behavior:** open an issue first, so we agree on it before you write code.
- **Security problem:** follow [SECURITY.md](SECURITY.md).

Do not attach your saves to a public issue: they may hold names of people.

## Development

You need a recent stable Rust. These checks need no phone and are the main ones that CI runs:

```sh
cargo fmt --all --check
cargo clippy --locked -p heimdall-types -p heimdall-core -p heimdall-adb -p heimdall-privileged -p heimdall-sync -p heimdall-cloud -p heimdall-drive -p heimdall-engine -p heimdall-view --all-targets -- -D warnings
cargo test --locked -p heimdall-types -p heimdall-core -p heimdall-adb -p heimdall-privileged -p heimdall-sync -p heimdall-cloud -p heimdall-drive -p heimdall-engine -p heimdall-view

cd nsh
./version.sh
cargo fmt --all --check
cargo clippy --locked -p heimdall-host --all-targets -- -D warnings
cargo test --locked -p heimdall-host
```

The screens and the APK also need [Native Shell](https://nsh.dev); the `nsh-screens` and `nsh-apk` workflows show the version and the commands. `nsh-apk` and `apk` sign with a key that only this repository has, so in a fork they stop at that step. An app signed with another key does not install over the original, and Google Drive sign-in does not work in it.

Pull requests only run `ci`, which does not compile the screens or the Kotlin layer: say in the description how you checked those.

Code, comments and commits are in English. The text of the app is in Brazilian Portuguese.

## Rules that protect a save

A change that breaks one of these is not accepted:

- The version in place becomes a backup before it is replaced, and an interrupted replacement can be finished or undone.
- The game is closed while its saves are replaced.
- A save that arrives is checked whole before it is used.
- When both sides changed, the person chooses. A date alone never decides.
- Deleting a save is never copied to the other phone.
- The privileged program takes ids, never paths.

## Adding a game

A game is a description in `crates/heimdall-types/src/games.rs`: package, folders, what is one save, what to copy and what to leave out. Its package also goes in `AndroidManifest.xml` and `InstalledGames.kt` of `crates/heimdall-bridge`. Before that, on a real phone:

1. The save folder is in `Android/data` and can be read over ADB.
2. The folder stays readable after the game is closed and opened again.
3. The game opens and saves over a file written over ADB. Keep a copy of the save somewhere else first.

The ids and roles of a released description can never change, because existing backups depend on them. Without a reader of its own, a game shows the name, date and size of each save.

## Releasing

1. Set the version in `nsh/nsh.json` (`version` and `build`), `nsh/Cargo.toml` and `nsh/host/Cargo.toml`, and update `nsh/Cargo.lock`. `nsh/version.sh` checks the first three.
2. Write the entry in `CHANGELOG.md`, with the date.
3. If a dependency changed, run `scripts/third-party-licenses.py` after a local build and commit the result.
4. Merge, then run `nsh-screens` and `nsh-apk` by hand on that commit, without `prototype` or `fast`. Both must pass.
5. Install that APK over the previous version on a real phone, then read, restore and sync a save.
6. Tag the commit of the run as `vX.Y.Z`.
7. Create the release with `heimdall-X.Y.Z.apk` (the `heimdall.apk` of the run, renamed), `SHA256SUMS`, made after renaming, and `THIRD_PARTY_LICENSES.txt`. Artifacts of a run expire in 14 days.

---

# Contribuindo com o Heimdall

Issues e pull requests são bem-vindos em português ou inglês.

## Antes de começar

- **Bug:** abra uma issue com a versão do Heimdall, o celular, a versão do Android, o jogo e a versão dele, e o que você fez.
- **Jogo:** use o formulário de sugestão de jogo. O README lista os que estão em estudo.
- **Recurso ou mudança de comportamento:** abra uma issue primeiro, para combinarmos antes de você escrever código.
- **Problema de segurança:** siga o [SECURITY.md](SECURITY.md#política-de-segurança).

Não anexe seus saves a uma issue pública: eles podem ter nomes de pessoas.

## Desenvolvimento

É preciso um Rust estável recente. As verificações principais do CI não precisam de celular; os comandos estão em [Development](#development).

As telas e o APK também precisam do [Native Shell](https://nsh.dev); os workflows `nsh-screens` e `nsh-apk` mostram a versão e os comandos. O `nsh-apk` e o `apk` assinam com uma chave que só este repositório tem, então em um fork eles param nessa etapa. Um app assinado com outra chave não instala por cima do original, e a entrada no Google Drive não funciona nele.

Pull requests só rodam o `ci`, que não compila as telas nem a camada Kotlin: diga na descrição como você as conferiu.

Código, comentários e commits são em inglês. O texto do app é em português do Brasil.

## Regras que protegem um save

Uma mudança que quebra uma destas regras não é aceita:

- A versão atual vira backup antes de ser substituída, e uma troca interrompida pode ser concluída ou desfeita.
- O jogo fica fechado enquanto os saves dele são substituídos.
- O save que chega é conferido inteiro antes de ser usado.
- Quando os dois lados mudaram, a pessoa escolhe. A data sozinha nunca decide.
- Apagar um save nunca é copiado para o outro celular.
- O programa privilegiado recebe ids, nunca caminhos.

## Adicionar um jogo

Um jogo é uma descrição em `crates/heimdall-types/src/games.rs`: pacote, pastas, o que é um save, o que copiar e o que deixar de fora. O pacote também entra no `AndroidManifest.xml` e no `InstalledGames.kt` de `crates/heimdall-bridge`. Antes disso, em um celular real:

1. A pasta de saves fica em `Android/data` e dá para ler por ADB.
2. A pasta continua legível depois de fechar e abrir o jogo de novo.
3. O jogo abre e salva por cima de um arquivo gravado por ADB. Guarde antes uma cópia do save em outro lugar.

Os ids e papéis de uma descrição já lançada nunca podem mudar, porque os backups existentes dependem deles. Sem um leitor próprio, o jogo mostra o nome, a data e o tamanho de cada save.

## Lançar uma versão

1. Mude a versão em `nsh/nsh.json` (`version` e `build`), `nsh/Cargo.toml` e `nsh/host/Cargo.toml`, e atualize o `nsh/Cargo.lock`. O `nsh/version.sh` confere os três primeiros.
2. Escreva a entrada no `CHANGELOG.md`, com a data.
3. Se uma dependência mudou, rode `scripts/third-party-licenses.py` depois de um build local e faça o commit do resultado.
4. Faça o merge e rode o `nsh-screens` e o `nsh-apk` manualmente nesse commit, sem `prototype` nem `fast`. Os dois precisam passar.
5. Instale esse APK por cima da versão anterior em um celular real, e leia, restaure e sincronize um save.
6. Crie a tag `vX.Y.Z` no commit dessa execução.
7. Crie a release com `heimdall-X.Y.Z.apk` (o `heimdall.apk` da execução, renomeado), `SHA256SUMS`, gerado depois de renomear, e `THIRD_PARTY_LICENSES.txt`. Os artefatos de uma execução expiram em 14 dias.
