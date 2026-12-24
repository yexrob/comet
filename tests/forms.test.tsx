// The list with nothing in it, and adding, then deleting, a computer.
import { expect, test } from "nsh/test";
import { open } from "./open";

for (const colorScheme of ["light", "dark"] as const) {
  test(`adding a computer, ${colorScheme}`, async () => {
    const app = await open("..", { network: "live", colorScheme });
    const shot = (name: string) => app.screenshot(`.nsh/shots/${name}-${colorScheme}.png`);
    await app.waitFor("还没有电脑");
    await shot("empty");
    await app.press("添加电脑");
    await app.press("没有装 Comet？用 SSH 连接");
    await app.waitFor("label:用户名");
    await app.type("label:用户名", "ann");
    await app.wait(500);
    await shot("add");
    expect(app.texts()).toContain("用 SSH 连接");
  });
  // The card says what went wrong, and gives back what was typed.
  test(`a computer that cannot be reached, ${colorScheme}`, async () => {
    const app = await open("..", { network: "live", colorScheme });
    await app.press("添加电脑");
    await app.press("没有装 Comet？用 SSH 连接");
    await app.waitFor("label:地址");
    // Nothing listens on this port.
    await app.type("label:地址", "127.0.0.1:9");
    await app.type("label:用户名", "ann");
    await app.type("label:密码", "none");
    await app.press("连接");
    await app.waitFor("连不上这个地址");
    await app.wait(500);
    await app.screenshot(`.nsh/shots/unreachable-${colorScheme}.png`);
    await app.press("返回修改");
    await app.waitFor("label:地址");
    await app.wait(500);
    // Not kept: it never worked.
    expect(app.texts()).toContain("还没有电脑");
  });
}
