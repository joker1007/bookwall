# frozen_string_literal: true

module Opds
  # A digest of everything a user's OPDS feeds are built from. It changes
  # whenever one of them could, so a feed built once is served again until then.
  class CatalogVersion
    # Sums over the rows of join tables without ids or timestamps: with the
    # count, they tell one set of rows from another of the same size.
    BOOK_AUTHORS = Arel.sql("TOTAL(book_id * 1000003 + author_id)")
    BOOK_TAGS = Arel.sql("TOTAL(book_id * 1000003 + tag_id)")
    COLLECTION_BOOKS = Arel.sql("TOTAL(book_id * 1000003 + collection_id)")
    FAVORITES = Arel.sql("TOTAL(book_id)")

    def self.for(user, library_ids:)
      new(user, library_ids).digest
    end

    def initialize(user, library_ids)
      @user = user
      @library_ids = library_ids
    end

    def digest
      Digest::SHA256.hexdigest(parts.to_json)
    end

    private

    attr_reader :user, :library_ids

    def parts
      books = Book.where(library_id: library_ids)
      collections = user.collections
      [
        library_ids,
        stamp(Library.where(id: library_ids)),
        stamp(books), books.maximum(:id),
        stamp(Series.where(library_id: library_ids)),
        stamp(Author.all), stamp(Tag.all),
        pairs(BookAuthor, BOOK_AUTHORS), pairs(BookTag, BOOK_TAGS),
        stamp(collections),
        pairs(CollectionBook.where(collection_id: collections.select(:id)), COLLECTION_BOOKS),
        pairs(Favorite.where(user_id: user.id), FAVORITES),
        stamp(ReadingProgress.where(user_id: user.id)),
        ActiveStorage::Attachment.where(record_type: "Book").pick(Arel.sql("COUNT(*)"), Arel.sql("MAX(id)")),
        ActiveStorage::VariantRecord.pick(Arel.sql("COUNT(*)"), Arel.sql("MAX(id)"))
      ]
    end

    def stamp(scope)
      scope.pick(Arel.sql("COUNT(*)"), Arel.sql("MAX(updated_at)"))
    end

    def pairs(scope, sum)
      scope.pick(Arel.sql("COUNT(*)"), sum)
    end
  end
end
