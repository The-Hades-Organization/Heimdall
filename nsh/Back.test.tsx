// The back button of Android, which only the simulated phone has: nothing is drawn, and
// with `--target linux` there is nothing to check.

import { expect, open, test } from "nsh/test";

const LONG = 120_000;

type App = Awaited<ReturnType<typeof open>>;

async function start(): Promise<App | null> {
  try {
    return await open(".", { platform: "android", locale: "pt-BR", reducedMotion: true });
  } catch (error) {
    if ((error as { code?: string }).code !== "ERR_NSH_TEST_UNSUPPORTED") throw error;
    return null;
  }
}

test("back leaves the pairing", async () => {
  const app = await start();
  if (!app) return;
  await app.press("label:Mais opções");
  await app.press("text:Parear outro celular");
  await app.waitFor("text:Parear os celulares");
  await app.back();
  await app.waitFor("text:Parear os celulares", { state: "gone" });
  await app.waitFor("text:3 saves para sincronizar");
}, LONG);

test("back leaves the setup opened over the list", async () => {
  const app = await start();
  if (!app) return;
  await app.press("label:Mais opções");
  await app.press("text:Outras telas");
  await app.press("text:Acesso perdido");
  await app.waitFor("id:setup-title");
  await app.back();
  await app.waitFor("id:setup-title", { state: "gone" });
}, LONG);

test("leaving during a copy only says that it goes on", async () => {
  const app = await start();
  if (!app) return;
  await app.press("label:Mais opções");
  await app.press("text:Estados");
  await app.press("id:Copiando");
  await app.waitFor("text:Enviando Ravena");
  await app.back();
  await app.waitFor("text:A cópia continua. Deixe o Heimdall aberto nos dois celulares.");
  expect(app.texts().includes("Enviando Ravena")).toBe(true);
}, LONG);

test("back leaves the backups, and first what is over them", async () => {
  const app = await start();
  if (!app) return;
  await app.press("label:Backups");
  await app.waitFor("id:backups-title");
  await app.press("text:Fazenda Cambucá >> nth=0");
  await app.waitFor("text:Restaurar Fazenda Cambucá?");
  await app.back();
  await app.waitFor("text:Restaurar Fazenda Cambucá?", { state: "gone" });
  expect(app.count("id:backups-title")).toBe(1);
  await app.back();
  await app.waitFor("id:backups-title", { state: "gone" });
  await app.waitFor("text:3 saves para sincronizar");
}, LONG);
