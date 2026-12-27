# Heimdall

[English](README.md) · [Site](https://heimdall-hades.vercel.app/pt-br/)

App Android para sincronizar saves de Terraria, Stardew Valley e TheoTown entre dois dispositivos Android, sem root.

**Situação:** em desenvolvimento, ainda sem versão lançada. O app mostra os saves, restaura backups e sincroniza os saves com outro celular. A restauração foi conferida em um dispositivo, nos dois jogos. A sincronização só foi testada com celulares simulados.

**Requer:** Android 11 ou mais novo, por causa da Depuração por Wi-Fi.

## Como funciona

- **Acesso aos saves:** o Android recente esconde `Android/data` dos outros apps. O Heimdall pareia com o celular em que está pela Depuração por Wi-Fi, como um computador faria, e roda um pequeno programa próprio com permissões de ADB. Não precisa de outro app. Depois de pareado, ele liga a Depuração por Wi-Fi sozinho quando precisa, o que exige Wi-Fi. O programa só mexe nas pastas dos dois jogos e nas do próprio Heimdall. Ele não aceita caminhos, só o id de um save, de um backup listado ou de um save recebido.
- **Detalhes do save:** os dados de fazenda, personagem e mundo vêm de dentro dos arquivos. Em versões do jogo que não conhece, o Heimdall mostra só o nome e a data, além do tamanho das fazendas do Stardew Valley.
- **Restaurar um backup:** o jogo precisa estar fechado. A versão atual vira backup antes de ser substituída, e uma troca interrompida é concluída ou desfeita quando o app volta a ler os saves. O Heimdall guarda 10 backups por save em `Documentos/Heimdall`, e eles continuam lá se o app for desinstalado. Outros apps com acesso a todos os arquivos conseguem lê-los.
- **Transferência:** direto entre os dois celulares pela rede local, cifrada e sem servidor. Os saves vão comprimidos, e de um save grande vai só o que mudou. Se ele não chegar igual ao original, vai de novo por completo, uma vez. O pareamento é por QR code, que vale uma vez e por 5 minutos. O app precisa estar aberto nos dois para começar.
- **Segurança:** o jogo precisa estar fechado nos dois celulares. O save que chega é conferido inteiro, e a versão substituída vira backup antes.
- **Conflitos:** quando um save mudou nos dois celulares, o Heimdall pergunta qual manter. Também pergunta quando a versão que mudou tem menos progresso, como um backup restaurado. Ele não mescla saves. Apagar um save em um celular não o apaga no outro.
- **Fora do app:** um tile nas Configurações rápidas e um widget mostram a última situação conhecida e abrem o app. O botão deles compara os dois celulares e, se nada precisar de resposta, copia. Depois de começar, a cópia continua com o app em segundo plano, com o andamento em uma notificação.
- **Com o app fechado (desligado por padrão):** cerca de uma vez por hora, no Wi-Fi e sem bateria fraca, o Heimdall copia, confere e comprime os saves que mudaram, para o envio depois ser mais rápido. Ele liga a Depuração por Wi-Fi se precisar e a deixa ligada, nunca substitui um save e não envia nada. As cópias ficam no celular, até 128 MB, e uma só é enviada se o save continuar igual.
- **Deixar versões no outro celular (desligado por padrão):** quando um save muda e fica igual por um minuto com o jogo fechado, esse trabalho também deixa a versão nova no outro celular. Isso só funciona com o Heimdall aberto lá; o que não chega fica em uma fila e é tentado de novo mais tarde. No outro celular, a versão espera em uma pasta privada até a pessoa usar ou descartar.

## Onde ficam os saves

| Jogo | Pasta em `Android/data` | O que sincronizar | Conferido em um dispositivo |
|---|---|---|---|
| Terraria | `com.and.games505.TerrariaPaid/` | `Players/` (com a pasta de mapa de cada personagem) e `Worlds/` | Leitura e gravação, por ADB |
| TheoTown | `info.flowersoft.theotown.theotown/` | `files/regions/`, um save por região (sem cidades avulsas, configurações nem plugins) | Só leitura, por ADB |
| Stardew Valley | `com.chucklefish.stardewvalley/files/Saves/` | A pasta de cada fazenda | Leitura e gravação, por ADB |

Versões de save aceitas: Terraria 1.4.0.1 a 1.4.6.2 e Stardew Valley 1.6. Só o Terraria 1.4.6.2 e o Stardew Valley 1.6.15 foram conferidos com saves reais.

## Código

| Caminho | Conteúdo |
|---|---|
| `crates/heimdall-core` | Encontra e lê os saves; guarda e restaura os backups; prepara e instala os saves copiados |
| `crates/heimdall-sync` | Pareamento, comparação e cópia entre os celulares |
| `crates/heimdall-types` | Tipos comuns ao núcleo, à camada Kotlin e à interface |
| `crates/heimdall-engine` | O que o app faz no celular, seja qual for a interface |
| `crates/heimdall-view` | Textos e decisões das telas, seja qual for a interface |
| `crates/heimdall-adb` | Cliente ADB: pareia com o celular, conecta e executa o programa abaixo |
| `crates/heimdall-privileged` | Programa que lê e substitui os saves, executado pelo ADB |
| `crates/heimdall-bridge` | A camada Kotlin e o plugin do Tauri da 1.x |
| `nsh` | Heimdall 2: a interface, em Rust, desenhada pelo [Native Shell](https://nsh.dev) |
| `src-tauri`, `frontend` | Heimdall 1.x, com Tauri e Leptos. Ficam até a 2.0 ser conferida em um dispositivo |

O workflow `nsh-apk` gera o APK do Heimdall 2, e o `nsh-screens` desenha cada tela com dados de exemplo. Com `[prototype]` na mensagem do commit, o `nsh-apk` gera um app com id e pastas próprios, para testar ao lado do instalado. O workflow `apk` gera a 1.x.

## Script para o dispositivo

`scripts/saves-adb.sh` precisa do `adb` e de um dispositivo com a depuração USB ativada.

```sh
scripts/saves-adb.sh recon [serial]   # aparelho, jogos e pastas de saves; só leitura
scripts/saves-adb.sh monitor          # uma linha a cada conexão ou desconexão
```

## Licença

[MIT](LICENSE)
