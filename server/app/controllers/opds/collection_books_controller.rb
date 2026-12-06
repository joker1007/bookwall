# frozen_string_literal: true

module Opds
  # Bulk add to a collection for first-party clients. The collection is picked
  # from the collections navigation feed advertised on acquisition feeds.
  class CollectionBooksController < BaseController
    def create
      collection = Current.user.collections.find(params[:collection_id])
      collection.add_books(accessible_books.where(id: Array(params[:book_ids])))
      head :no_content
    end
  end
end
