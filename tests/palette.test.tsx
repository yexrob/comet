// Everything there is to do, in one list with a search.
import { expect, test } from "nsh/test";
import { open } from "./open";

for (const colorScheme of ["light", "dark"] as const) {
  test(`all there is to do, ${colorScheme}`, async () => {
    const app = await open("..", { network: "live", colorScheme });
    const shot = (name: string) => app.screenshot(`.nsh/shots/${name}-${colorScheme}.png`);
    await app.waitFor("核对", { timeout: 20000 });
    await app.wait(500);
    await app.press("核对");
    await app.wait(700);
    await app.press("一致，继续");
    await app.waitFor("给结账页加上 Apple Pay", { timeout: 20000 });
    await app.wait(800);
    // The mouse pulls no list on a Mac; the menu opens the same.
    await app.press("label:筛选和添加");
    await app.chooseMenuItem("命令面板");
    await app.waitFor("label:搜索命令", { timeout: 4000 });
    await app.wait(600);
    await shot("palette");
    await app.type("label:搜索命令", "apple");
    await app.wait(400);
    await shot("palette-found");
    expect(app.texts()).toContain("标签");
    await app.clear("label:搜索命令");
    await app.type("label:搜索命令", "主题");
    await app.wait(300);
    await app.press("label:终端主题…");
    await app.wait(400);
    await shot("palette-theme");
    await app.press("label:返回命令");
    await app.wait(300);
    await app.press("label:关闭命令面板");
    await app.wait(700);
    expect(app.texts()).not.toContain("切换动态列表");
  });
}
