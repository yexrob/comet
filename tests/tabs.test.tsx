// A tab with two panes, and all tabs at once, against the computer of the
// look test.
import { expect, test } from "nsh/test";
import { open } from "./open";

for (const colorScheme of ["light", "dark"] as const) {
  test(`panes and tabs, ${colorScheme}`, async () => {
    const app = await open("..", { network: "live", colorScheme });
    const shot = (name: string) => app.screenshot(`.nsh/shots/${name}-${colorScheme}.png`);
    await app.waitFor("核对", { timeout: 20000 });
  await app.wait(500);
  await app.press("核对");
    await app.press("一致，继续");
    await app.waitFor("bash", { timeout: 20000 });
  await app.wait(500);
  await app.press("bash >> nth=1");
    await app.wait(1500);
    await shot("panes");
    await app.press("label:第 2 个分屏");
    await app.wait(500);
    await shot("panes-map");
    await app.press("label:更多");
    await app.chooseMenuItem("标签总览");
    await app.wait(1500);
    await shot("overview");
    await app.press("label:给结账页加上 Apple Pay");
    await app.waitFor("label:返回", { timeout: 20000 });
    await app.wait(900);
    await shot("zoomed");
    expect(app.texts()).toContain("给结账页加上 Apple Pay");
    // Closed by mistake: it is still there.
    await app.press("label:更多");
    await app.chooseMenuItem("关闭标签");
    await app.waitFor("撤销");
    await app.wait(700);
    await shot("closed");
    expect(app.texts()).not.toContain("给结账页加上 Apple Pay");
    await app.press("撤销");
    await app.waitFor("给结账页加上 Apple Pay");
  });
  test(`an agent asks, ${colorScheme}`, async () => {
    const app = await open("..", { network: "live", colorScheme });
    await app.waitFor("核对", { timeout: 20000 });
  await app.wait(500);
  await app.press("核对");
    await app.press("一致，继续");
    await app.waitFor("退款接口超时排查", { timeout: 20000 });
  await app.wait(500);
  await app.press("退款接口超时排查");
    await app.waitFor("Codex 要运行一条命令", { timeout: 20000 });
    await app.wait(500);
    await app.screenshot(`.nsh/shots/ask-${colorScheme}.png`);
    // The computer runs one of each: the first allows it, the next has none.
    await app.press("允许一次");
    await app.wait(900);
    await app.screenshot(`.nsh/shots/allowed-${colorScheme}.png`);
    expect(app.texts()).not.toContain("Codex 要运行一条命令");
  });
}
