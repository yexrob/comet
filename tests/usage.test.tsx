// How much of its plan the agent in front has used.
import { expect, test } from "nsh/test";
import { open } from "./open";

const enter = async (colorScheme: "light" | "dark") => {
  const app = await open("..", { network: "live", colorScheme });
  await app.waitFor("核对", { timeout: 20000 });
  await app.wait(500);
  await app.press("核对");
  await app.press("一致，继续");
  await app.waitFor("给结账页加上 Apple Pay", { timeout: 20000 });
  await app.wait(700);
  return app;
};

for (const colorScheme of ["light", "dark"] as const) {
test(`what is used is told, ${colorScheme}`, async () => {
  const app = await enter(colorScheme);
  const shot = (name: string) => app.screenshot(`.nsh/shots/${name}-${colorScheme}.png`);
  await app.press("给结账页加上 Apple Pay");
  await app.waitFor("label:用量，5 小时已用 42%，7 天已用 63%", { timeout: 15000 });
  await app.wait(1200);
  await shot("usage-mark");
  await app.press("label:用量，5 小时已用 42%，7 天已用 63%");
  await app.waitFor("Claude Code 用量");
  await app.wait(120);
  await shot("usage-opens");
  await app.wait(900);
  await shot("usage-card");
  const said = app.texts().join(" ");
  for (const words of ["5 小时", "42", "2 小时 14 分钟后重置", "7 天", "63", "1 天 18 小时后重置"]) expect(said).toContain(words);
  await app.press("label:刷新用量");
  await app.wait(1500);
  await app.press("label:收起用量");
  await app.wait(600);
  expect(app.texts()).not.toContain("Claude Code 用量");
  await app.press("label:返回");
  await app.wait(800);
  // Codex: its own numbers, one nearly and one all used.
  await app.press("退款接口超时排查");
  await app.waitFor("label:用量，5 小时已用 86%，7 天已用 100%", { timeout: 15000 });
  await app.wait(1000);
  await app.press("label:用量，5 小时已用 86%，7 天已用 100%");
  await app.waitFor("Codex 用量");
  await app.wait(900);
  await shot("usage-codex");
  expect(app.texts().join(" ")).toContain("25 分钟前更新");
});
}

test("missing numbers are no zero", async () => {
  const app = await enter("light");
  await app.press("给结账页加上 Apple Pay");
  await app.waitFor("label:用量，没读到", { timeout: 15000 });
  await app.wait(500);
  await app.press("label:用量，没读到");
  await app.waitFor("没读到用量");
  await app.wait(900);
  await app.screenshot(".nsh/shots/usage-missing.png");
  await app.press("label:重试");
  await app.waitFor("正在读取…");
  await app.waitFor("没读到用量", { timeout: 8000 });
});
