import { fileURLToPath } from "node:url";
import { test, expect } from "./helpers/test-base";

const FIXTURES_PATH = fileURLToPath(
  new URL("../../../server/spec/fixtures/files", import.meta.url),
);

test("the sidebar leads to the books read most recently", async ({ page, signup }) => {
  await signup();

  const libRes = await page.request.post("/api/libraries", {
    data: { name: "Reader Fixtures", path: FIXTURES_PATH },
  });
  expect(libRes.ok()).toBeTruthy();
  const lib = (await libRes.json()) as { id: number };
  expect((await page.request.post(`/api/libraries/${lib.id}/scans`)).status()).toBe(202);

  const listRes = await page.request.get(`/api/books?library_id=${lib.id}`);
  const { books } = (await listRes.json()) as {
    books: { id: number; title: string; file_format: string }[];
  };
  const cbz = books.find((b) => b.file_format === "cbz")!;
  const unread = books.find((b) => b.id !== cbz.id)!;
  const progRes = await page.request.patch(`/api/books/${cbz.id}/progress`, {
    data: { current_page: 1 },
  });
  expect(progRes.ok()).toBeTruthy();

  await page.goto("/ui/");
  await page.locator('aside a[href="/ui/recent-reads"]').click();

  await expect(page).toHaveURL(/\/ui\/recent-reads$/);
  const main = page.getByRole("main");
  await expect(main.getByRole("link", { name: cbz.title, exact: true }).first()).toBeVisible();
  await expect(main.getByRole("link", { name: unread.title, exact: true })).toHaveCount(0);
});
