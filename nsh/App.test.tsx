// Puts the screen in each made-up state, as the owner does from "Mais opções", and saves
// a picture of it. Runs on GTK: `nsh test App.test.tsx --target
// linux --headless`, or without `--target` for the same checks and no pictures.

import { expect, open, test } from "nsh/test";

const LONG = 240_000;
const THEMES = ["light", "dark"] as const;

type Options = Parameters<typeof open>[1];
type App = Awaited<ReturnType<typeof open>>;

const start = (options: Options = {}) =>
  open(".", {
    locale: "pt-BR",
    reducedMotion: true,
    safeArea: { top: 24, bottom: 24 },
    ...options,
  });

/** Only a real platform draws: without one, the tests check everything else. */
async function picture(app: App, name: string) {
  try {
    await app.screenshot(`screenshots/${name}`);
  } catch (error) {
    if ((error as { code?: string }).code !== "ERR_NSH_TEST_UNSUPPORTED") throw error;
  }
}

/** The line of the list, its file name and the title that the panel must have. */
const STATES = [
  ["Pronto para copiar", "ready", "3 saves para sincronizar"],
  ["Lendo os saves", "reading", "Lendo os saves"],
  ["Procurando o outro celular", "searching", "Procurando o Moto da sala"],
  ["Copiando", "copying", "Enviando Ravena"],
  ["Cópia pronta", "done", "Tudo igual nos dois"],
  ["Tudo igual", "same", "Tudo igual nos dois"],
  ["Escolher versão", "conflict", "Qual Fazenda Cambucá vale?"],
  ["Apagado no outro celular", "deleted", "Enviar Ravena de novo?"],
  ["Cópia com problema", "failed", "Problema ao copiar Vale Torto"],
  ["Jogo aberto", "game-open", "Problema ao copiar 2 saves"],
  ["Saves de fora", "blocked", "Nada para copiar agora"],
  ["Restauração interrompida", "interrupted", "3 saves para sincronizar"],
  ["Outro celular não achado", "unreachable", "Sem ligação com o Moto da sala"],
  ["Sem acesso aos saves", "no-access", "A Depuração por Wi-Fi está desligada"],
  ["Leitura falhou", "read-failed", "Não deu para ler os saves"],
  ["Nenhum save", "empty", "Nenhum save neste celular"],
  ["Nenhum jogo instalado", "no-games", "Nenhum jogo instalado"],
  ["Nomes longos", "long-names", "Qual Fazenda do Vale Encantado"],
] as const;

async function show(app: App, line: string) {
  await app.press("label:Mais opções");
  await app.press("text:Estados");
  const at = STATES.findIndex(([name]) => name === line);
  const isFarDown = at < 0 || at > 7;
  if (isFarDown) await app.scroll("text:Estados de exemplo", 2_000);
  await app.press(`id:${line}`);
  await app.waitFor("text:Estados de exemplo", { state: "gone" });
}

const title = (app: App) => app.texts("id:panel-title").join(" ");

for (const theme of THEMES) {
  test(`every state, ${theme}`, async () => {
    const app = await start({ colorScheme: theme });
    const wrong: string[] = [];
    for (const [line, file, expected] of STATES) {
      try {
        await show(app, line);
        await picture(app, `${file}-${theme}.png`);
        if (!title(app).startsWith(expected)) wrong.push(`${line}: ${title(app)}`);
      } catch (error) {
        // One broken state must not cost the pictures of the others.
        wrong.push(`${line}: ${(error as Error).message.slice(0, 200)}`);
      }
    }
    expect(wrong).toEqual([]);
  }, LONG);

  test(`the sheet of a save, ${theme}`, async () => {
    const app = await start({ colorScheme: theme });
    await app.press("text:Ravena");
    await picture(app, `sheet-sides-${theme}.png`);
    await app.press("label:Fechar");
    await app.waitFor("id:sheet-title", { state: "gone" });
  }, LONG);

  test(`the choice of a version, ${theme}`, async () => {
    const app = await start({ colorScheme: theme });
    await show(app, "Escolher versão");
    await app.press("text:Comparar versões");
    await picture(app, `sheet-choice-${theme}.png`);
    await app.press("role:radio >> nth=0");
    await picture(app, `sheet-picked-${theme}.png`);
    await app.press("text:Manter a deste celular");
    expect(title(app)).toBe("3 saves para sincronizar");
  }, LONG);

  test(`the question before closing a game, ${theme}`, async () => {
    const app = await start({ colorScheme: theme });
    await show(app, "Jogo aberto");
    await app.press("text:Fechar o Terraria");
    await picture(app, `dialog-${theme}.png`);
    await app.press("text:Cancelar");
  }, LONG);

  test(`the other pieces, ${theme}`, async () => {
    const app = await start({ colorScheme: theme });
    await show(app, "Peças");
    await picture(app, `pieces-${theme}.png`);
    await app.press("text:Mostrar um aviso");
    await app.waitFor("text:Desfazer");
    await picture(app, `snackbar-${theme}.png`);
  }, LONG);
}

/** The line of the list, its file name and a text that the screen must have. */
const KEPT = [
  ["Backups: lendo", "backups-loading", "Deste celular"],
  ["Backups: nenhum", "backups-empty", "Nenhum backup ainda"],
  ["Backups: nomes iguais", "backups-same-names", "Ravena, personagem (Ravena2)"],
  ["Backups: leitura falhou", "backups-failure", "Não deu para ler os backups"],
  ["Backups: sem acesso", "backups-no-access", "A Depuração por Wi-Fi está desligada"],
  ["Backups: antigos de fora", "backups-left-behind", "2 backups antigos não puderam ser lidos."],
  ["Restaurando", "restore-running", "Restaurando Vale Torto"],
  ["Restauração que falhou", "restore-unchanged", "O save não mudou"],
  ["Restauração com o jogo aberto", "restore-game-open", "Fechar o Terraria"],
  ["Restauração sem resposta", "restore-unsure", "O save pode ter mudado"],
  ["App fechado: desligado", "ahead-off", "Deixar os saves prontos"],
  ["App fechado: ligado", "ahead-on", "Mandar para o outro celular"],
  ["App fechado: recusado", "ahead-refused", "Nada está sendo preparado"],
  ["Atalhos: nenhum", "shortcuts-none", "Aumente para ver mais"],
  ["Atalhos: na tela", "shortcuts-added", "Na tela inicial"],
  ["Atalhos: na mão", "shortcuts-by-hand", "A tela inicial não aceitou o pedido."],
] as const;

for (const theme of THEMES) {
  test(`backups and the app closed, ${theme}`, async () => {
    const wrong: string[] = [];
    for (const [line, file, expected] of KEPT) {
      const app = await start({ colorScheme: theme });
      try {
        await show(app, line);
        await picture(app, `${file}-${theme}.png`);
        if (!app.texts().some((text) => text.includes(expected))) wrong.push(line);
      } catch (error) {
        wrong.push(`${line}: ${(error as Error).message.slice(0, 200)}`);
      }
    }
    expect(wrong).toEqual([]);
  }, LONG);

  test(`a restore asks, runs and can be undone, ${theme}`, async () => {
    const app = await start({ colorScheme: theme });
    await app.press("label:Backups");
    await app.waitFor("id:backups-title");
    expect(app.texts().join(" ")).toContain("Documentos/Heimdall-NSH");
    await picture(app, `backups-${theme}.png`);
    await app.press("text:Fazenda Cambucá >> nth=0");
    await app.waitFor("text:Restaurar Fazenda Cambucá?");
    await picture(app, `restore-${theme}.png`);
    await app.press("text:Cancelar");
    await app.waitFor("id:dialog-title", { state: "gone" });
    await app.press("text:Fazenda Cambucá >> nth=0");
    await app.press("id:dialog-answer");
    await app.waitFor("text:Backup de Fazenda Cambucá restaurado", { timeout: 10_000 });
    await picture(app, `restored-${theme}.png`);
    await app.press("text:Desfazer");
    await app.waitFor("text:Restauração de Fazenda Cambucá desfeita", { timeout: 10_000 });
    // The button of Android is in `Back.test.tsx`.
    await app.press("label:Voltar");
    await app.waitFor("id:backups-title", { state: "gone" });
  }, LONG);

  test(`the sheet of a save leads to its backups, ${theme}`, async () => {
    const app = await start({ colorScheme: theme });
    await app.press("text:Vale Torto");
    await app.press("text:Ver 4 backups");
    await app.waitFor("id:backups-title");
    await picture(app, `backups-target-${theme}.png`);
  }, LONG);
}

test("the menu leads to the widgets, which can be added", async () => {
  const app = await start();
  await app.press("label:Mais opções");
  await app.press("text:Atalhos e widgets");
  await app.waitFor("id:shortcuts-title");
  expect(app.texts()).not.toContain("Na tela inicial");
  await app.scroll("id:shortcuts-title", 600);
  await picture(app, "shortcuts-middle.png");
  await app.press("id:Um jogo");
  await app.waitFor("text:Na tela inicial", { timeout: 10_000 });
  await app.scroll("id:shortcuts-title", 2_000);
  await picture(app, "shortcuts-end.png");
  await app.scroll("id:shortcuts-title", -4_000);
  await app.press("label:Fechar");
  await app.waitFor("id:shortcuts-title", { state: "gone" });
}, LONG);

test("the widgets with text at 200%", async () => {
  const app = await start({ fontScale: 2 });
  await show(app, "Atalhos: na tela");
  await picture(app, "shortcuts-font-2.png");
  await app.scroll("id:shortcuts-title", 700);
  await picture(app, "shortcuts-font-2-widget.png");
}, LONG);

test("the two permissions of the app closed are apart", async () => {
  const app = await start();
  await show(app, "App fechado: desligado");
  expect(app.count("role:switch")).toBe(1);
  await app.press("role:switch");
  await app.waitFor("text:Mandar para o outro celular");
  expect(app.count("role:switch")).toBe(2);
  await app.press("role:switch >> nth=1");
  await app.press("role:switch >> nth=0");
  await app.waitFor("text:Mandar para o outro celular", { state: "gone" });
}, LONG);

test("backups with text at 200% and in a wide window", async () => {
  const large = await start({ fontScale: 2 });
  await large.press("label:Backups");
  await picture(large, "backups-font-2.png");
  await large.press("text:Fazenda Cambucá >> nth=0");
  await picture(large, "restore-font-2.png");
  const wide = await start({ width: 900, height: 420 });
  await wide.press("label:Backups");
  await picture(wide, "backups-wide.png");
}, LONG);

test("a group closes into its summary", async () => {
  const app = await start();
  await app.press("text:Terraria");
  expect(app.texts()).not.toContain("Ravena");
  await picture(app, "collapsed.png");
}, LONG);

test("a copy goes to its end", async () => {
  const app = await start({ reducedMotion: false });
  await app.press("text:Sincronizar");
  await app.waitFor("text:Enviando Ravena");
  await picture(app, "copying-moving.png");
  await app.waitFor("text:Tudo igual nos dois", { timeout: 20_000 });
  await picture(app, "done-moving.png");
}, LONG);

test("back closes a sheet", async () => {
  const app = await start();
  await app.press("text:Ravena");
  await app.waitFor("id:sheet-title");
  await app.back();
  await app.waitFor("id:sheet-title", { state: "gone" });
}, LONG);

for (const fontScale of [1.3, 2]) {
  test(`text at ${fontScale * 100}%`, async () => {
    const app = await start({ fontScale });
    await picture(app, `font-${fontScale}.png`);
    await show(app, "Escolher versão");
    await app.press("text:Comparar versões");
    await picture(app, `font-${fontScale}-sheet.png`);
  }, LONG);
}

test("wide and short windows", async () => {
  const wide = await start({ width: 900, height: 420 });
  await picture(wide, "wide.png");
  const narrow = await start({ width: 320, height: 640 });
  await picture(narrow, "narrow.png");
}, LONG);

test("every button has a name and 48 points", async () => {
  const app = await start();
  const small: string[] = [];
  const buttons = app.count("role:button");
  expect(buttons).toBeGreaterThan(8);
  for (let i = 0; i < buttons; i++) {
    const { width, height } = app.layout(`role:button >> nth=${i}`);
    if (width < 48 || height < 48) small.push(`${i}: ${width} x ${height}`);
  }
  expect(small).toEqual([]);
  const unnamed = JSON.stringify(app.accessibility()).match(/"role":"button"[^{}]*"name":""/g);
  expect(unnamed).toBeNull();
}, LONG);
