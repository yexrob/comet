// The list, its search, the view by need, the settings and the card, against
// the computer of the look test.
import { expect, test } from "nsh/test";
import { open } from "./open";

for (const colorScheme of ["light", "dark"] as const) {
  test(`the list of computers, ${colorScheme}`, async () => {
    const app = await open("..", { network: "live", colorScheme });
    const shot = (name: string) => app.screenshot(`.nsh/shots/${name}-${colorScheme}.png`);
    await app.waitFor("核对", { timeout: 20000 });
  await app.wait(500);
  await app.press("核对");
    await app.wait(700);
    await shot("trust");
    await app.press("一致，继续");
    await app.waitFor("给结账页加上 Apple Pay", { timeout: 20000 });
    await app.wait(800);
    await shot("home");
    await app.press("label:折叠 >> nth=0");
    await app.wait(700);
    await shot("folded");
    expect(app.texts()).toContain("storefront");
    await app.press("label:展开");
    await app.wait(500);
    await app.press("label:搜索");
    await app.type("label:搜索会话", "Apple");
    await app.wait(700);
    await shot("search");
    await app.press("label:关闭搜索");
    await app.wait(600);
    await app.press("label:动态");
    await app.wait(800);
    await shot("needs");
    // Each agent has a line, also those that share a tab.
    expect(app.texts()).toContain("左边的活");
    expect(app.texts()).toContain("右边的活");
    await app.press("label:折叠 >> nth=0");
    await app.wait(700);
    await shot("needs-folded");
    await app.press("label:展开");
    await app.wait(500);
    await app.press("label:动态");
    await app.wait(500);
    await app.press("label:设置");
    await app.wait(800);
    await shot("settings");
    await app.press("终端");
    await app.wait(700);
    await shot("settings-terminal");
  });
}
