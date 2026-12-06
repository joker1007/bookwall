# frozen_string_literal: true

module Opds
  # Bulk favorite for first-party clients, advertised on acquisition feeds.
  class FavoritesController < BaseController
    def create
      rows = accessible_books.where(id: Array(params[:book_ids])).ids.map do |book_id|
        {user_id: Current.user.id, book_id: book_id, created_at: Time.current}
      end
      Favorite.upsert_all(rows, unique_by: %i[user_id book_id]) if rows.any?
      head :no_content
    end
  end
end
