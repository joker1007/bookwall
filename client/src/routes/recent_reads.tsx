import { useTranslation } from "react-i18next";
import { GridSkeleton } from "@/components/common/GridSkeleton";
import { VirtualBookGrid } from "@/components/books/VirtualBookGrid";
import { VirtualBookList } from "@/components/books/VirtualBookList";
import { useRecentReads } from "@/hooks/useBooks";
import { useUiStore } from "@/stores/uiStore";

const NO_SELECTION = new Set<number>();

export default function RecentReadsPage() {
  const { t } = useTranslation();
  const query = useRecentReads();
  const displayMode = useUiStore((s) => s.displayMode);
  const itemSize = useUiStore((s) => s.itemSize);
  const books = query.data?.books;

  return (
    <section className="flex flex-col gap-4 px-3 py-6">
      <h1 className="text-2xl font-semibold tracking-tight md:text-3xl">
        {t("books.list.recentReads")}
      </h1>
      {query.isPending ? (
        <GridSkeleton itemSize={itemSize} />
      ) : query.isError ? (
        <p className="text-sm text-destructive">{t("books.detail.loadFailed")}</p>
      ) : !books || books.length === 0 ? (
        <p className="rounded-lg border border-dashed border-border p-8 text-center text-sm text-muted-foreground">
          {t("books.list.recentReadsEmpty")}
        </p>
      ) : displayMode === "grid" ? (
        <VirtualBookGrid
          books={books}
          itemSize={itemSize}
          selectionMode={false}
          selectedIds={NO_SELECTION}
          onToggleSelect={() => {}}
        />
      ) : (
        <VirtualBookList
          books={books}
          selectionMode={false}
          selectedIds={NO_SELECTION}
          onToggleSelect={() => {}}
        />
      )}
    </section>
  );
}
