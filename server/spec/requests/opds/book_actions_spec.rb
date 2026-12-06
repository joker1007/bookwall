# frozen_string_literal: true

require "rails_helper"

RSpec.describe "Opds book actions", type: :request do
  include_context "opds feed request"

  let(:headers) { {"Authorization" => auth_header} }
  let(:books) { create_list(:book, 2, library: library) }
  let(:foreign_book) { create(:book, library: create(:library, owner: create(:user))) }

  describe "POST /opds/favorites" do
    it "requires authentication" do
      post "/opds/favorites", params: {book_ids: books.map(&:id)}, as: :json
      expect(response).to have_http_status(:unauthorized)
    end

    it "favorites the given books, ignoring inaccessible ones" do
      post "/opds/favorites", params: {book_ids: books.map(&:id) + [foreign_book.id]}, headers: headers, as: :json

      expect(response).to have_http_status(:no_content)
      expect(Favorite.where(user_id: user.id).pluck(:book_id)).to match_array(books.map(&:id))
    end

    it "is idempotent" do
      Favorite.create!(user: user, book: books.first)

      post "/opds/favorites", params: {book_ids: books.map(&:id)}, headers: headers, as: :json

      expect(response).to have_http_status(:no_content)
      expect(Favorite.where(user_id: user.id).count).to eq(2)
    end
  end

  describe "POST /opds/collections/:collection_id/books" do
    let(:collection) { create(:collection, user: user) }

    it "requires authentication" do
      post "/opds/collections/#{collection.id}/books", params: {book_ids: books.map(&:id)}, as: :json
      expect(response).to have_http_status(:unauthorized)
    end

    it "adds the given books, ignoring inaccessible and already collected ones" do
      collection.books << books.first

      post "/opds/collections/#{collection.id}/books",
        params: {book_ids: books.map(&:id) + [foreign_book.id]}, headers: headers, as: :json

      expect(response).to have_http_status(:no_content)
      expect(collection.reload.book_ids).to match_array(books.map(&:id))
    end

    it "does not expose another user's collection" do
      theirs = create(:collection, user: create(:user))

      post "/opds/collections/#{theirs.id}/books", params: {book_ids: books.map(&:id)}, headers: headers, as: :json

      expect(response).to have_http_status(:not_found)
      expect(theirs.reload.book_ids).to be_empty
    end
  end

  describe "capability links" do
    it "advertises the favorites and collections endpoints on acquisition feeds" do
      get "/opds/recent", headers: headers

      doc = Nokogiri::XML(response.body)
      atom = {"atom" => "http://www.w3.org/2005/Atom"}
      favorites = doc.at_xpath("/atom:feed/atom:link[@rel='https://bookwall.joker1007.net/rel/favorites']", atom)
      collections = doc.at_xpath("/atom:feed/atom:link[@rel='https://bookwall.joker1007.net/rel/collections']", atom)
      expect(favorites["href"]).to eq("/opds/favorites")
      expect(collections["href"]).to eq("/opds/collections")
    end
  end
end
