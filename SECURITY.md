# Security policy

**English** · [Português (Brasil)](#política-de-segurança)

Heimdall runs a program with ADB permissions, which reach far more than the saves, and accepts data from another phone and from Google Drive. A bug in those places is a security issue.

## Reporting a vulnerability

Report it privately: **Security → Report a vulnerability** on this repository ([direct link](https://github.com/The-Hades-Organization/Heimdall/security/advisories/new)). Do not open a public issue or pull request about it.

Include the version, the phone and Android version, the steps, what happened and what you expected. Do not send real saves, pairing codes or account data.

## Supported versions

Only the latest version receives fixes. It is on the [Releases page](https://github.com/The-Hades-Organization/Heimdall/releases/latest).

## In scope

- **The privileged program:** reading, writing or running anything beyond the supported games and Heimdall's own folders, or obeying another app.
- **Pairing and transfer:** pairing without the QR code, reading or changing a save on the way, or a received save that writes outside its folder.
- **Google Drive:** access to anything beyond Heimdall's own folder, a leaked token, or a file there that makes Heimdall lose a good save.
- **Saves and backups:** a crafted file that makes Heimdall replace a save without a backup, or delete backups it should keep.

## Out of scope

These are known, and described in the README:

- Other apps with access to all files can read the backups in `Documents/Heimdall`.
- Saves on Google Drive are not encrypted by Heimdall.
- Wireless debugging stays on with the options for work with the app closed.

Problems that need root or an unlocked phone in hand are also out of scope.

---

# Política de segurança

O Heimdall roda um programa com permissões de ADB, que alcançam muito mais que os saves, e aceita dados de outro celular e do Google Drive. Um bug nesses pontos é um problema de segurança.

## Reportando uma vulnerabilidade

Reporte de forma privada: **Security → Report a vulnerability** neste repositório ([link direto](https://github.com/The-Hades-Organization/Heimdall/security/advisories/new)). Não abra issue nem pull request pública sobre ela.

Inclua a versão, o celular e a versão do Android, os passos, o que aconteceu e o que era esperado. Não envie saves reais, códigos de pareamento nem dados de conta.

## Versões suportadas

Só a versão mais recente recebe correções. Ela está na [página de versões](https://github.com/The-Hades-Organization/Heimdall/releases/latest).

## No escopo

- **O programa privilegiado:** ler, gravar ou executar algo além dos jogos suportados e das pastas do Heimdall, ou obedecer a outro app.
- **Pareamento e transferência:** parear sem o QR code, ler ou alterar um save no caminho, ou um save recebido que grave fora da pasta dele.
- **Google Drive:** acesso a algo além da pasta do Heimdall, token vazado, ou um arquivo de lá que faça o Heimdall perder um save bom.
- **Saves e backups:** um arquivo forjado que faça o Heimdall substituir um save sem backup, ou apagar backups que deveria manter.

## Fora do escopo

Estes pontos são conhecidos e estão no README:

- Outros apps com acesso a todos os arquivos conseguem ler os backups em `Documentos/Heimdall`.
- Os saves no Google Drive não são cifrados pelo Heimdall.
- A Depuração por Wi-Fi fica ligada com as opções de trabalho com o app fechado.

Também ficam fora os problemas que exigem root ou o celular desbloqueado em mãos.
