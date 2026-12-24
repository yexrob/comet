// A row pushed aside shows what can be done with it: a name of one's own,
// and closing it. Against the computer of the look test.
import { expect, test } from "nsh/test";
import { open } from "./open";

for (const colorScheme of ["light", "dark"] as const) {
  test(`a row pushed aside, ${colorScheme}`, async () => {
    const app = await open("..", { network: "live", colorScheme });
    const shot = (name: string) => app.screenshot(`.nsh/shots/aside-${name}-${colorScheme}.png`);
    const row = "给结账页加上 Apple Pay";
    await app.waitFor("核对", { timeout: 20000 });
    await app.wait(500);
    await app.press("核对");
    await app.wait(700);
    await app.press("一致，继续");
    await app.waitFor(row, { timeout: 20000 });
    await app.wait(800);
    await app.drag(row, { x: -150, y: 0 });
    await app.wait(800);
    await shot("open");
    // Another one takes its place.
    await app.drag("退款接口超时排查", { x: -150, y: 0 });
    await app.wait(800);
    await shot("other");
    expect(app.shows(`label:重命名 ${row}`)).toBe(false);
    // A tap puts it back, and does not open it.
    await app.press("等你批准");
    await app.wait(800);
    expect(app.shows("label:关闭 退款接口超时排查")).toBe(false);
    expect(app.shows("label:搜索")).toBe(true);

    await app.drag(row, { x: -150, y: 0 });
    await app.wait(700);
    await app.press(`label:重命名 ${row}`);
    await app.waitFor("重命名标签");
    await app.wait(700);
    await shot("name");
    await app.clear("label:标签名字");
    await app.type("label:标签名字", "结账 #1");
    await app.press("保存");
    await app.waitFor("结账 #1", { timeout: 6000 });
    await app.wait(700);
    await shot("named");
    expect(app.texts()).not.toContain(row);

    await app.drag("结账 #1", { x: -150, y: 0 });
    await app.wait(700);
    await app.press("label:重命名 结账 #1");
    await app.waitFor("恢复自动名字");
    await app.wait(700);
    await shot("name-again");
    await app.press("恢复自动名字");
    await app.waitFor(row, { timeout: 6000 });
    await app.wait(700);

    await app.drag(row, { x: -150, y: 0 });
    await app.wait(700);
    await app.press(`label:关闭 ${row}`);
    await app.waitFor("撤销");
    expect(app.texts()).not.toContain(row);
    await app.press("撤销");
    await app.waitFor(row);
    await app.wait(500);
    await shot("back");
  }, 60000);
}
