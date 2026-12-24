// The plus beside the panes: a shell, or an agent in one.
import { expect, test } from "nsh/test";
import { open } from "./open";

test("a terminal and an agent come beside", async () => {
  const app = await open("..", { network: "live", colorScheme: "light" });
  await app.waitFor("核对", { timeout: 20000 });
  await app.wait(500);
  await app.press("核对");
  await app.press("一致，继续");
  await app.waitFor("给结账页加上 Apple Pay", { timeout: 20000 });
  await app.wait(700);
  await app.press("给结账页加上 Apple Pay");
  await app.waitFor("label:用量，5 小时已用 42%，7 天已用 63%", { timeout: 15000 });
  await app.wait(600);
  await app.press("label:添加 >> nth=2");
  await app.chooseMenuItem("Codex");
  await app.waitFor("label:第 2 个分屏", { timeout: 10000 });
  // It is known for a Codex, and in front.
  await app.waitFor("label:用量，5 小时已用 86%，7 天已用 100%", { timeout: 15000 });
  // It has nothing to read yet, and may ask first: the terminal shows.
  expect(app.accessibility("取消，看终端")).toBe(null);
  await app.wait(800);
  await app.screenshot(".nsh/shots/add-codex.png");
  await app.press("label:添加 >> nth=2");
  await app.chooseMenuItem("终端");
  await app.waitFor("label:第 3 个分屏", { timeout: 10000 });
  await app.wait(1500);
  await app.screenshot(".nsh/shots/add-shell.png");
  // A shell has no plan.
  expect(app.accessibility("label:用量，5 小时已用 86%，7 天已用 100%")).toBe(null);
}, 60000);
