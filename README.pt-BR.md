# Heimdall

[English](README.md)

App Android para sincronizar saves de Terraria e Stardew Valley entre dois dispositivos Android, sem root.

**Situação:** em planejamento. Ainda não há app para instalar.

## Como deve funcionar

- **Acesso aos saves:** o Android recente esconde `Android/data` dos outros apps. O Heimdall vai acessar a pasta pelo [Shizuku](https://github.com/RikkaApps/Shizuku), que dá permissões de ADB sem root.
- **Transferência:** direto entre os dispositivos pelo Wi-Fi, com pareamento por QR code e sem servidor.
- **Segurança:** backup antes de cada substituição e jogo fechado durante a cópia.
- **Conflitos:** quando um save mudou nos dois dispositivos, o Heimdall pergunta qual manter. Ele não mescla saves.

## Onde ficam os saves

| Jogo | Pasta em `Android/data` | O que sincronizar | Conferido em um dispositivo |
|---|---|---|---|
| Terraria | `com.and.games505.TerrariaPaid/` | `Players/` (com a pasta de mapa de cada personagem) e `Worlds/` | Leitura: sim. Gravação: ainda não |
| Stardew Valley | `com.chucklefish.stardewvalley/files/Saves/` | A pasta de cada fazenda | Ainda não |

## Script para o dispositivo

`scripts/saves-adb.sh` precisa do `adb` e de um dispositivo com a depuração USB ativada.

```sh
scripts/saves-adb.sh recon [serial]   # aparelho, jogos e pastas de saves; só leitura
scripts/saves-adb.sh monitor          # uma linha a cada conexão ou desconexão
```

## Licença

[MIT](LICENSE)
