# frozen_string_literal: true

module Opds
  class FeedsController < BaseController
    RECENT_READS_LIMIT = 20

    # Its order follows the progress, which the cache does not.
    before_action :serve_cached_feed, except: :recent_reads

    def root
      helpers = view_context_helpers
      xml = Opds::FeedBuilder.navigation(
        title: "Bookwall",
        id: "urn:bookwall:root",
        self_url: helpers.opds_root_path,
        entries: [
          {title: "Recent", href: helpers.opds_recent_path, id: "urn:bookwall:recent"},
          {title: "Recently Read", href: helpers.opds_recent_reads_path, id: "urn:bookwall:recent-reads"},
          {title: "Favorites", href: helpers.opds_favorites_path, id: "urn:bookwall:favorites"},
          {title: "All Libraries", href: helpers.opds_libraries_path, id: "urn:bookwall:libraries"},
          {title: "Series", href: helpers.opds_series_index_path, id: "urn:bookwall:series"},
          {title: "Authors", href: helpers.opds_authors_index_path, id: "urn:bookwall:authors"},
          {title: "Tags", href: helpers.opds_tags_index_path, id: "urn:bookwall:tags"},
          {title: "Collections", href: helpers.opds_collections_index_path, id: "urn:bookwall:collections"}
        ],
        links: [Opds::FeedBuilder.progress_sync_link(helpers)]
      )
      render_navigation(xml)
    end

    def recent
      books = accessible_books.order(added_at: :desc).limit(100)
                  .includes(:authors, :tags, :series)
                  .with_attached_cover
      render_acquisition_feed("Recent", "urn:bookwall:recent", view_context_helpers.opds_recent_path, books)
    end

    def recent_reads
      books = ReadingProgress
        .for_user(Current.user)
        .read
        .in_libraries(accessible_library_ids)
        .order(last_read_at: :desc)
        .limit(RECENT_READS_LIMIT)
        .includes(book: [:authors, :tags, :series, {cover_attachment: :blob}])
        .map(&:book)
      render_acquisition_feed(
        "Recently Read", "urn:bookwall:recent-reads",
        view_context_helpers.opds_recent_reads_path, books
      )
    end

    def favorites
      user = Current.user
      scope = Book.joins(:favorites).where(favorites: {user_id: user.id})
                  .where(library_id: accessible_library_ids)
      facets = build_facets(scope) { |filters| view_context_helpers.opds_favorites_path(filters) }
      books = facets.books.includes(:authors, :tags, :series).with_attached_cover
      render_acquisition_feed(
        "Favorites", "urn:bookwall:favorites",
        view_context_helpers.opds_favorites_path(active_facet_params), books, facets: facets.links
      )
    end

    def libraries
      helpers = view_context_helpers
      entries = accessible_libraries.order(:name).map do |lib|
        {title: lib.name, href: helpers.opds_library_path(library_id: lib.id), id: "urn:bookwall:library:#{lib.id}"}
      end
      xml = Opds::FeedBuilder.navigation(
        title: "Libraries",
        id: "urn:bookwall:libraries",
        self_url: helpers.opds_libraries_path,
        entries: entries
      )
      render_navigation(xml)
    end

    def library
      lib = find_accessible_library!(params[:library_id])
      facets = build_facets(lib.books) do |filters|
        view_context_helpers.opds_library_path(filters.merge(library_id: lib.id))
      end
      books = facets.books.includes(:authors, :tags, :series).with_attached_cover.order(:title)
      render_acquisition_feed(
        lib.name, "urn:bookwall:library:#{lib.id}",
        view_context_helpers.opds_library_path(active_facet_params.merge(library_id: lib.id)),
        books, facets: facets.links
      )
    end

    def series_index
      helpers = view_context_helpers
      series = Series.accessible_by(Current.user).order(:name).to_a
      first_books = Books::FirstBookPreloader.for_series(series, library_ids: accessible_library_ids)
      entries = series.map do |s|
        {
          title: s.name,
          href: helpers.opds_series_path(series_id: s.id),
          id: "urn:bookwall:series:#{s.id}"
        }.merge(Opds::FeedBuilder.cover_hrefs(first_books[s.id]))
      end
      xml = Opds::FeedBuilder.navigation(
        title: "Series",
        id: "urn:bookwall:series",
        self_url: helpers.opds_series_index_path,
        entries: entries
      )
      render_navigation(xml)
    end

    def series_show
      series = Series.accessible_by(Current.user).find(params[:series_id])
      books = series.books.includes(:authors, :tags, :series).with_attached_cover.in_series_order
      render_acquisition_feed(series.name, "urn:bookwall:series:#{series.id}",
                              view_context_helpers.opds_series_path(series_id: series.id), books)
    end

    def authors_index
      helpers = view_context_helpers
      authors = Author.accessible_by(Current.user).order(:name).to_a
      first_books = Books::FirstBookPreloader.for_authors(authors, library_ids: accessible_library_ids)
      entries = authors.map do |a|
        {
          title: a.name,
          href: helpers.opds_author_path(author_id: a.id),
          id: "urn:bookwall:author:#{a.id}"
        }.merge(Opds::FeedBuilder.cover_hrefs(first_books[a.id]))
      end
      xml = Opds::FeedBuilder.navigation(
        title: "Authors",
        id: "urn:bookwall:authors",
        self_url: helpers.opds_authors_index_path,
        entries: entries
      )
      render_navigation(xml)
    end

    def author_show
      author = Author.accessible_by(Current.user).find(params[:author_id])
      books = author.books.where(library_id: accessible_library_ids)
                    .includes(:authors, :tags, :series).with_attached_cover.order(:title)
      render_acquisition_feed(author.name, "urn:bookwall:author:#{author.id}",
                              view_context_helpers.opds_author_path(author_id: author.id), books)
    end

    def tags_index
      helpers = view_context_helpers
      entries = Tag.accessible_by(Current.user).order(:name).map do |t|
        {
          title: t.name,
          href: helpers.opds_tag_path(tag_id: t.id),
          id: "urn:bookwall:tag:#{t.id}"
        }
      end
      xml = Opds::FeedBuilder.navigation(
        title: "Tags",
        id: "urn:bookwall:tags",
        self_url: helpers.opds_tags_index_path,
        entries: entries
      )
      render_navigation(xml)
    end

    def tag_show
      tag = Tag.accessible_by(Current.user).find(params[:tag_id])
      books = tag.books.where(library_id: accessible_library_ids)
                 .includes(:authors, :tags, :series).with_attached_cover.order(:title)
      render_acquisition_feed(tag.name, "urn:bookwall:tag:#{tag.id}",
                              view_context_helpers.opds_tag_path(tag_id: tag.id), books)
    end

    def collections_index
      helpers = view_context_helpers
      collections = Current.user.collections.order(:name).to_a
      first_books = Books::FirstBookPreloader.for_collections(collections, library_ids: accessible_library_ids)
      entries = collections.map do |c|
        {
          title: c.name,
          href: helpers.opds_collection_path(collection_id: c.id),
          id: "urn:bookwall:collection:#{c.id}"
        }.merge(Opds::FeedBuilder.cover_hrefs(first_books[c.id]))
      end
      xml = Opds::FeedBuilder.navigation(
        title: "Collections",
        id: "urn:bookwall:collections",
        self_url: helpers.opds_collections_index_path,
        entries: entries
      )
      render_navigation(xml)
    end

    def collection_show
      collection = Current.user.collections.find(params[:collection_id])
      books = collection.books.where(library_id: accessible_library_ids)
                .includes(:authors, :tags, :series).with_attached_cover.order(:title)
      render_acquisition_feed(collection.name, "urn:bookwall:collection:#{collection.id}",
                              view_context_helpers.opds_collection_path(collection_id: collection.id), books)
    end

    private

    def view_context_helpers
      Rails.application.routes.url_helpers
    end

    def build_facets(scope, &path_for)
      Opds::Facets.new(
        scope: scope,
        tag_id: params[:tag_id],
        url_builder: ->(tag_id:) { path_for.call({tag_id: tag_id}.compact) }
      )
    end

    def active_facet_params
      {tag_id: params[:tag_id].presence}.compact
    end

    def render_acquisition_feed(title, id, self_url, books, facets: [])
      books = books.to_a
      xml = Opds::FeedBuilder.acquisition(
        title: title, id: id, self_url: self_url, books: books,
        helpers: view_context_helpers, facets: facets
      )
      render_feed(xml, book_ids: books.map(&:id))
    end
  end
end
