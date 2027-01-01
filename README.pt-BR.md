# Heimdall

[English](README.md) · [Site](https://heimdall-hades.vercel.app/pt-br/)

App Android que copia saves de jogos de um celular para outro e guarda backups deles, sem root.

**Jogos hoje:** Terraria, Stardew Valley e TheoTown. Há outros planejados: veja [O que vem depois](#o-que-vem-depois).

**Situação:** a 3.1.0 é a primeira versão pública: [baixe aqui](https://github.com/The-Hades-Organization/Heimdall/releases/latest) e veja [Instalar](#instalar). Ela foi conferida em celulares reais: ler e restaurar saves dos três jogos, sincronizar entre dois celulares, enviar para o Google Drive e trazer de volta.

**Requer:** Android 11 ou mais novo, por causa da Depuração por Wi-Fi. O app está em português do Brasil.

Se esta ferramenta foi útil para você, considere deixar uma ⭐: ajuda outras pessoas a encontrá-la.

## Instalar

É preciso um celular com Android 11 ou mais novo, de 64 bits (`arm64-v8a`), em uma rede Wi-Fi. Para copiar entre dois celulares, instale e prepare o Heimdall nos dois.

**Antes do primeiro uso, guarde uma cópia dos saves importantes.** O Heimdall faz um backup antes de substituir um save, mas uma cópia em outro lugar não depende dele. Com um cabo USB, o computador costuma mostrar as pastas listadas em [Jogos suportados](#jogos-suportados).

1. No celular, abra a [página de versões](https://github.com/The-Hades-Organization/Heimdall/releases/latest) e baixe o arquivo que termina em `.apk`.
2. Abra o arquivo baixado. O Android pergunta se o navegador pode instalar apps: permita e volte. Depois você pode tirar essa permissão.
3. O Android pode avisar que não conhece o app ou o desenvolvedor, porque ele não vem da Play Store. Só continue se o arquivo veio da página acima. Em celulares Samsung, o Bloqueador automático pode recusar a instalação até ser desligado.
4. Abra cada jogo uma vez. Se ele não tiver nenhum save, crie um: sem isso, o Heimdall não tem o que mostrar.
5. Abra o Heimdall. Ele mostra três etapas, feitas uma vez em cada celular:
   1. **"Ativar as Opções do desenvolvedor":** toque em "Abrir Sobre o telefone" e toque 7 vezes em "Número de compilação". Em alguns celulares ele fica dentro de "Informações do software".
   2. **"Ligar a Depuração por Wi-Fi":** toque em "Abrir a Depuração", ligue a chave e volte ao Heimdall. Se o Android perguntar, permita nesta rede.
   3. **"Parear com código":** toque em "Parear" e permita as notificações. Toque em "Abrir a Depuração" e na opção de parear com código. Deixe aberta a janela com os 6 números, puxe as notificações por cima dela, toque em "Digitar código" na do Heimdall e digite os números. A janela fecha se você sair dela.
6. Com o celular pronto, toque em "Ver os saves". Para copiar para outro celular, toque em "Parear com o outro celular" e leia com um deles o QR code do outro.

**Atualizar:** baixe o APK novo e instale por cima do antigo. Os saves, os backups e as configurações continuam.

**Desinstalar:** como qualquer outro app. Os saves continuam nos jogos e os backups continuam em `Documentos/Heimdall`. Se você não usa a Depuração por Wi-Fi para mais nada, desligue-a também.

<details>
<summary>Conferir o arquivo (opcional)</summary>

Em um computador, compare o SHA-256 do APK com o do arquivo `SHA256SUMS`, na mesma página:

```sh
sha256sum -c SHA256SUMS                         # Linux
shasum -a 256 -c SHA256SUMS                     # macOS
Get-FileHash heimdall-*.apk -Algorithm SHA256   # Windows, no PowerShell
```

Todas as versões são assinadas com o mesmo certificado. O `apksigner verify --print-certs`, do SDK do Android, precisa mostrar este SHA-256:

```
6977b1449acaed8f8fc2925326fd8d47bb05a30ce3957c5d52b6bb1154ba2ffd
```

</details>

## Como funciona

- **Acesso aos saves:** o Android recente esconde `Android/data` dos outros apps. O Heimdall pareia com o celular em que está pela Depuração por Wi-Fi, como um computador faria, e roda um pequeno programa próprio com permissões de ADB. Não precisa de outro app. Depois de pareado, ele liga a Depuração por Wi-Fi sozinho quando precisa, o que exige Wi-Fi. O programa só mexe nas pastas dos jogos suportados e nas do próprio Heimdall. Ele não aceita caminhos, só ids (de um save, de um backup listado, de um save recebido ou de um jogo suportado) e impressões digitais de versões. Também pode fechar um jogo suportado, quando a pessoa pede.
- **Detalhes do save:** os dados de fazenda, personagem, mundo e região vêm de dentro dos arquivos. Em versões do jogo que não conhece, o Heimdall mostra só o nome e a data, além do tamanho das fazendas do Stardew Valley e das regiões do TheoTown.
- **Restaurar um backup:** o jogo precisa estar fechado. A versão atual vira backup antes de ser substituída, e uma troca interrompida é concluída ou desfeita quando o app volta a ler os saves. O Heimdall guarda 10 backups por save em `Documentos/Heimdall`, e eles continuam lá se o app for desinstalado. Outros apps com acesso a todos os arquivos conseguem lê-los.
- **Transferência:** direto entre os dois celulares pela rede local, cifrada e sem servidor. Os saves vão comprimidos, e de um save grande vai só o que mudou. Se ele não chegar igual ao original, vai de novo por completo, uma vez. O pareamento é por QR code, que vale uma vez e por 5 minutos. O app precisa estar aberto nos dois para começar.
- **Segurança:** o jogo precisa estar fechado nos dois celulares. O save que chega é conferido inteiro, e a versão substituída vira backup antes.
- **Conflitos:** quando um save mudou nos dois celulares, o Heimdall pergunta qual manter. Também pergunta quando a versão que mudou tem menos progresso, como um backup restaurado. Ele não mescla saves. Apagar um save em um celular não o apaga no outro.
- **Google Drive (opcional):** guarda uma cópia dos saves na conta Google da pessoa, para trazer a outro celular mesmo com o primeiro desligado. O Heimdall usa uma pasta própria e não tem acesso aos outros arquivos. Os saves não são cifrados pelo Heimdall: quem entrar na conta consegue ler. Ficam pelo menos as 3 últimas versões de cada save de cada celular. Desconectar o Heimdall nas configurações do Drive apaga essas cópias. Por enquanto, o Google só aceita as contas cadastradas como testadoras.
- **Enviar ao Drive depois de jogar (desligado por padrão):** cerca de uma vez por hora, em Wi-Fi sem limite de dados, sem bateria fraca e com o jogo fechado. Saves acima de 32 MB só vão manualmente. Deixa a Depuração por Wi-Fi ligada. Trazer um save sempre pede um toque.
- **Fora do app:** um tile nas Configurações rápidas e widgets mostram a última situação conhecida e abrem o app. O botão deles compara os dois celulares e, se nada precisar de resposta, copia. Depois de começar, a cópia continua com o app em segundo plano, com o andamento em uma notificação.
- **Com o app fechado (desligado por padrão):** cerca de uma vez por hora, no Wi-Fi e sem bateria fraca, o Heimdall copia, confere e comprime os saves que mudaram, para o envio depois ser mais rápido. Ele liga a Depuração por Wi-Fi se precisar e a deixa ligada, nunca substitui um save e não envia nada, a menos que uma das opções para isso esteja ligada. As cópias ficam no celular, até 128 MB, e uma só é enviada se o save continuar igual.
- **Deixar versões no outro celular (desligado por padrão):** quando um save muda e fica igual por um minuto com o jogo fechado, esse trabalho também deixa a versão nova no outro celular. Isso só funciona com o Heimdall aberto lá; o que não chega fica em uma fila e é tentado de novo mais tarde. No outro celular, a versão espera em uma pasta privada até a pessoa usar ou descartar.

## Jogos suportados

| Jogo | Pasta em `Android/data` | O que é um save |
|---|---|---|
| Terraria | `com.and.games505.TerrariaPaid/` | Um personagem de `Players/`, com a pasta de mapa dele, ou um mundo de `Worlds/` |
| Stardew Valley | `com.chucklefish.stardewvalley/files/Saves/` | A pasta de uma fazenda |
| TheoTown | `info.flowersoft.theotown.theotown/files/regions/` | Uma região com as cidades dela. Cidades avulsas, configurações e plugins ficam de fora |

Leitura e gravação foram conferidas em um celular nos três. Versões de save aceitas: Terraria 1.4.0.1 a 1.4.6.2 e Stardew Valley 1.6. Só o Terraria 1.4.6.2 e o Stardew Valley 1.6.15 foram conferidos com saves reais.

## O que vem depois

Planos, sem data e sem ordem definida. Um jogo só entra depois que os saves dele são lidos e gravados em um celular real.

**Jogos em estudo**

| Jogo | O que falta saber |
|---|---|
| Minecraft | Só daria para alcançar mundos guardados no armazenamento "Externo" do jogo; ainda não conferido |
| Spaceflight Simulator | Que pasta uma instalação nova usa |
| Mindustry | Se a campanha abre sem copiar o arquivo de configurações |
| Unciv | Se o jogo aceita um save automático trocado |
| PPSSPP | Como achar a pasta que a pessoa escolheu |

**App**

- Google Drive aberto a qualquer conta Google.
- Apagar versões escolhidas do Google Drive.

**Fora de alcance:** jogos que guardam os saves só no armazenamento interno do Android, que não dá para ler sem root. Peace, Death! é um deles. Balatro provavelmente também, mas isso não foi confirmado.

Para sugerir um jogo, [abra uma issue](https://github.com/The-Hades-Organization/Heimdall/issues/new/choose).

## Código

| Caminho | Conteúdo |
|---|---|
| `crates/heimdall-core` | Encontra e lê os saves; guarda e restaura os backups; prepara e instala os saves copiados |
| `crates/heimdall-sync` | Pareamento, comparação e cópia entre os celulares |
| `crates/heimdall-types` | Tipos comuns ao núcleo, à camada Kotlin e à interface |
| `crates/heimdall-engine` | O que o app faz no celular, seja qual for a interface |
| `crates/heimdall-view` | Textos e decisões das telas, seja qual for a interface |
| `crates/heimdall-cloud` | O que fica no Google Drive: versões, histórico e limpeza |
| `crates/heimdall-drive` | As requisições ao Google Drive |
| `crates/heimdall-adb` | Cliente ADB: pareia com o celular, conecta e executa o programa abaixo |
| `crates/heimdall-privileged` | Programa que lê e substitui os saves, executado pelo ADB |
| `crates/heimdall-bridge` | A camada Kotlin e o plugin do Tauri da 1.x |
| `nsh` | O app desde a 2.0: a interface, em Rust, desenhada pelo [Native Shell](https://nsh.dev) |
| `src-tauri`, `frontend` | Heimdall 1.x, com Tauri e Leptos. Sem desenvolvimento, serão removidos |

O workflow `nsh-apk` gera o APK, e o `nsh-screens` desenha cada tela com dados de exemplo. Com `[prototype]` na mensagem do commit, o `nsh-apk` gera um app com id e pastas próprios, para testar ao lado do instalado. O workflow `apk` gera a 1.x.

## Script para o dispositivo

`scripts/saves-adb.sh` precisa do `adb` e de um dispositivo com a depuração USB ativada.

```sh
scripts/saves-adb.sh recon [serial]   # aparelho, jogos e pastas de saves; só leitura
scripts/saves-adb.sh monitor          # uma linha a cada conexão ou desconexão
```

## Contribuir

Veja o [CONTRIBUTING.md](CONTRIBUTING.md#contribuindo-com-o-heimdall). Problemas de segurança seguem o [SECURITY.md](SECURITY.md#política-de-segurança), nunca uma issue pública.

## Licença

[MIT](LICENSE). O software de terceiros dentro do APK está em [THIRD_PARTY_LICENSES.txt](THIRD_PARTY_LICENSES.txt).

Projeto não oficial, sem ligação com as empresas dos jogos.
