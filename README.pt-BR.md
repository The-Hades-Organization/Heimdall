# Heimdall

[English](README.md)

App Android para sincronizar saves de Terraria e Stardew Valley entre dois dispositivos Android, sem root.

**Situação:** em desenvolvimento, ainda sem versão lançada. O app encontra e mostra os saves de um celular, e lista e restaura os backups deles. Nada cria o primeiro backup ainda: isso chega com a sincronização, na v0.3. A restauração foi conferida em um dispositivo, com uma fazenda do Stardew Valley.

**Requer:** Android 11 ou mais novo, por causa da Depuração por Wi-Fi.

## Como funciona

Hoje:

- **Acesso aos saves:** o Android recente esconde `Android/data` dos outros apps. O Heimdall lê a pasta pelo [Shizuku](https://github.com/RikkaApps/Shizuku), que dá permissões de ADB sem root. O processo privilegiado só mexe nas pastas dos dois jogos e nos backups do próprio Heimdall. Ele não aceita caminhos, só o id de um backup listado.
- **Detalhes do save:** os dados de fazenda, personagem e mundo vêm de dentro dos arquivos. Em versões do jogo que não conhece, o Heimdall mostra só o nome e a data, além do tamanho das fazendas do Stardew Valley.
- **Restaurar um backup:** o jogo precisa estar fechado. A versão atual vira backup antes de ser substituída, e uma restauração interrompida é concluída ou desfeita na próxima vez que o app ler os saves. O Heimdall guarda 10 backups por save, na pasta do próprio app: desinstalar o app apaga todos.

Planejado:

- **Transferência:** direto entre os dispositivos pelo Wi-Fi, com pareamento por QR code e sem servidor.
- **Segurança:** as mesmas regras de backup e jogo fechado para os saves que chegam do outro dispositivo.
- **Conflitos:** quando um save mudou nos dois dispositivos, o Heimdall pergunta qual manter. Ele não mescla saves.

## Onde ficam os saves

| Jogo | Pasta em `Android/data` | O que sincronizar | Conferido em um dispositivo |
|---|---|---|---|
| Terraria | `com.and.games505.TerrariaPaid/` | `Players/` (com a pasta de mapa de cada personagem) e `Worlds/` | Leitura e gravação, por ADB |
| Stardew Valley | `com.chucklefish.stardewvalley/files/Saves/` | A pasta de cada fazenda | Leitura e gravação, por ADB |

Versões de save aceitas: Terraria 1.4.0.1 a 1.4.6.2 e Stardew Valley 1.6. Só o Terraria 1.4.6.2 e o Stardew Valley 1.6.15 foram conferidos com saves reais.

## Código

| Caminho | Conteúdo |
|---|---|
| `crates/heimdall-core` | Encontra e lê os saves; guarda e restaura os backups |
| `crates/heimdall-types` | Tipos comuns ao núcleo, à camada Kotlin e à interface |
| `crates/heimdall-privileged` | Biblioteca JNI carregada pelo serviço do Shizuku |
| `crates/heimdall-bridge` | Plugin do Tauri e a camada Kotlin |
| `src-tauri` | App Tauri |
| `frontend` | Interface em Leptos |

O workflow `apk` gera um APK de teste. Para ver as telas no navegador com dados de exemplo, rode `trunk serve --features samples` em `frontend/`.

## Script para o dispositivo

`scripts/saves-adb.sh` precisa do `adb` e de um dispositivo com a depuração USB ativada.

```sh
scripts/saves-adb.sh recon [serial]   # aparelho, jogos e pastas de saves; só leitura
scripts/saves-adb.sh monitor          # uma linha a cada conexão ou desconexão
```

## Licença

[MIT](LICENSE)
