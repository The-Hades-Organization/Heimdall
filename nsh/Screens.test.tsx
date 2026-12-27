// The screens around the main one: the setup of the phone, the pairing, the dialogs and
// what arrived. As in `App.test.tsx`, each one is a made-up state and a picture.

import { expect, open, test } from "nsh/test";

const LONG = 240_000;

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

/** The line of the list, its file name and a text that the screen must have. */
const STAGES = [
  ["Preparo do zero", "setup-new", "Abrir Sobre o telefone"],
  ["Preparo na Depuração", "setup-wifi", "Já liguei"],
  ["Preparo no pareamento", "setup-pair", "Parear"],
  ["Esperando o código", "setup-code", "Digite o código na notificação do Heimdall."],
  ["Código errado", "setup-code-failed", "Parear"],
  ["Celular pronto", "setup-done", "Ver os saves"],
  ["Acesso perdido", "setup-again", "Parear de novo"],
  ["Android sem resposta", "setup-no-status", "O Android não respondeu"],
  ["Parear com QR", "pair", "No outro celular, toque em Ler QR"],
  ["Parear, fazendo o QR", "pair-making", "Mostrar QR"],
  ["Parear, com problema", "pair-failed", "O pareamento não terminou"],
  ["Parear lendo o QR", "pair-scan", "Pareando"],
  ["Parear outro", "pair-other", "O Heimdall pareia com um celular por vez."],
  ["Desemparelhar", "unpair", "Desemparelhar o Moto da sala?"],
  ["Desemparelhar com problema", "unpair-failed", "Não deu para apagar o pareamento."],
  ["Jogo que não fechou", "close-failed", "O Terraria não fechou"],
  ["Versões que chegaram", "arrivals", "Fazenda Cambucá: chegou uma versão"],
  ["Versão com problema", "arrival-failed", "O jogo está aberto. Feche o jogo"],
  ["Drive sem conta", "drive-new", "Entrar com o Google"],
  ["Drive com saves", "drive", "Enviar agora"],
  ["Drive vazio", "drive-empty", "Nenhum save no Drive ainda."],
  ["Drive enviando", "drive-sending", "Enviando"],
  ["Drive com envio automático", "drive-auto", "Enviar depois de jogar"],
  ["Drive automático com problema", "drive-auto-failed", "O último envio automático não deu certo."],
  ["Drive com envio que parou", "drive-cut", "O último envio parou antes do fim"],
  ["Drive sem permissão", "drive-sign-in", "Entre de novo no Google"],
] as const;

async function show(app: App, line: string) {
  await app.press("label:Mais opções");
  await app.press("text:Outras telas");
  await app.waitFor("text:Outras telas de exemplo");
  if (STAGES.findIndex(([name]) => name === line) > 9) {
    await app.scroll("text:Outras telas de exemplo", 2_000);
  }
  await app.press(`text:${line} >> nth=0`);
  await app.waitFor("text:Outras telas de exemplo", { state: "gone" });
}

const says = (app: App, text: string) => app.texts().some((own) => own.startsWith(text));

async function everyStage(options: Options, suffix: string, only?: readonly string[]) {
  let app = await start(options);
  const wrong: string[] = [];
  for (const [line, file, expected] of STAGES) {
    if (only && !only.includes(file)) continue;
    try {
      await show(app, line);
      await picture(app, `${file}-${suffix}.png`);
      if (!says(app, expected)) wrong.push(`${line}: ${app.texts().join(" | ").slice(0, 300)}`);
    } catch (error) {
      wrong.push(`${line}: ${(error as Error).message.slice(0, 200)}`);
    }
    // The button of Android that leaves these screens is not one that GTK has.
    app = await start(options);
  }
  expect(wrong).toEqual([]);
}

for (const theme of ["light", "dark"] as const) {
  test(`the screens around the main one, ${theme}`, async () => {
    await everyStage({ colorScheme: theme }, theme);
  }, LONG);
}

test("the screens around the main one, text at 200%", async () => {
  const files = ["setup-new", "setup-code", "setup-done", "pair", "pair-scan", "close-failed", "arrival-failed", "drive-new", "drive-auto-failed"];
  await everyStage({ fontScale: 2 }, "font-2", files);
}, LONG);

test("the menu pairs and unpairs", async () => {
  const app = await start();
  await app.press("label:Mais opções");
  await picture(app, "menu-light.png");
  await app.press("text:Parear outro celular");
  await app.waitFor("text:Parear os celulares");
  await app.press("text:Ler QR");
  expect(says(app, "Aponte para o QR do outro celular")).toBe(true);
  await app.press("label:Voltar");
  await app.waitFor("text:Parear os celulares", { state: "gone" });
  await app.press("label:Mais opções");
  await app.press("text:Desemparelhar o Moto da sala");
  await app.press("text:Desemparelhar");
  await app.waitFor("text:Moto da sala desemparelhado");
  await app.press("label:Mais opções");
  expect(says(app, "Parear com o outro celular")).toBe(true);
}, LONG);

test("a game closes only after the answer", async () => {
  const app = await start();
  await show(app, "Jogo que não fechou");
  await app.press("text:Cancelar");
  expect(says(app, "O Terraria não fechou")).toBe(false);
  await app.press("text:Fechar o Terraria");
  await app.waitFor("text:Fechar o Terraria?");
  await app.back();
  await app.waitFor("text:Fechar o Terraria?", { state: "gone" });
}, LONG);

test("the ways out are explained", async () => {
  let app = await start();
  await show(app, "Preparo do zero");
  await app.press("text:Como fazer");
  await app.waitFor("id:help-title");
  await picture(app, "help-how-to.png");
  await app.press("label:Fechar");
  await app.waitFor("id:help-title", { state: "gone" });
  app = await start();
  for (const [state, name] of [
    ["Outro celular não achado", "help-connect"],
    ["Sem acesso aos saves", "help-fix"],
  ] as const) {
    await app.press("label:Mais opções");
    await app.press("text:Estados");
    await app.scroll("text:Estados de exemplo", 2_000);
    await app.press(`id:${state}`);
    await app.press("text:Como resolver");
    await app.waitFor("id:help-title");
    await picture(app, `${name}.png`);
    await app.press("label:Fechar");
    await app.waitFor("id:help-title", { state: "gone" });
  }
}, LONG);

test("a version that arrived is used or thrown away", async () => {
  const app = await start();
  await show(app, "Versões que chegaram");
  await app.press("text:Descartar >> nth=0");
  expect(says(app, "Fazenda Cambucá: chegou")).toBe(false);
  await app.press("text:Usar esta versão");
  await app.waitFor("text:Ravena atualizado");
  expect(app.count("id:arrivals")).toBe(0);
}, LONG);

test("Drive is optional, and sends by itself only when asked", async () => {
  const app = await start();
  await app.press("label:Mais opções");
  await app.press("text:Google Drive");
  await app.waitFor("id:drive-title");
  expect(says(app, "É opcional.")).toBe(true);
  expect(app.count("id:drive-auto")).toBe(0);
  await app.press("text:Entrar com o Google");
  await app.waitFor("id:drive-auto");
  expect(app.count("id:drive-sent")).toBe(0);
  await app.press("text:Enviar agora");
  await app.waitFor("id:drive-sent");
  // Off until the person turns it on.
  await picture(app, "drive-sent.png");
  expect(app.count("role:switch")).toBe(1);
  await app.press("role:switch");
  await picture(app, "drive-auto-on.png");
  await app.press("label:Voltar");
  await app.waitFor("id:drive-title", { state: "gone" });
}, LONG);

test("a send that stopped starts again from its card", async () => {
  const app = await start();
  await show(app, "Drive com envio que parou");
  expect(app.count("id:drive-sent")).toBe(0);
  await app.press("text:Tentar de novo");
  await app.waitFor("id:drive-sent");
  expect(says(app, "O último envio parou")).toBe(false);
}, LONG);

test("a wide window", async () => {
  await everyStage({ width: 900, height: 420 }, "wide", ["setup-pair", "pair"]);
}, LONG);
