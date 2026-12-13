# frozen_string_literal: true

module Opds
  # Reading progress kept apart from the feeds it shows in. A feed is built
  # with a slot where each book's pse:lastRead goes, so it can be cached
  # whatever the progress, and the slots are filled, or dropped for clients
  # that fetch the progress on its own, when it is served.
  module Progress
    SLOT = / pse:lastRead="\{\{progress:(\d+):(\d+)\}\}"/

    module_function

    def slot(book)
      "{{progress:#{book.id}:#{book.page_count}}}"
    end

    def strip(xml)
      xml.gsub(SLOT, "")
    end

    # pse:lastRead is 1-based per spec while current_page is 0-based, hence +1 (clamped).
    def fill(xml, user)
      ids = xml.scan(SLOT).map { |id, _| id.to_i }
      return xml if ids.empty?

      progress = ReadingProgress.for_user(user).where(book_id: ids).index_by(&:book_id)
      xml.gsub(SLOT) do
        read = progress[Regexp.last_match(1).to_i]
        next "" unless read

        last_read = [read.current_page + 1, Regexp.last_match(2).to_i].min
        %( pse:lastRead="#{last_read}" pse:lastReadDate="#{read.last_read_at.utc.iso8601}")
      end
    end

    def of_books(book_ids, user)
      progress = ReadingProgress.for_user(user).where(book_id: book_ids).order(:book_id)
      progress.map do |read|
        {
          book_id: read.book_id,
          current_page: read.current_page,
          progress_fraction: read.progress_fraction,
          last_read_at: read.last_read_at.utc.iso8601
        }
      end
    end
  end
end
