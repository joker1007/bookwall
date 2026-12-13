# frozen_string_literal: true

require "rails_helper"

RSpec.describe "OPDS feed cache", type: :request do
  include_context "opds feed request"
  include ActiveSupport::Testing::TimeHelpers

  around do |example|
    store = Rails.cache
    Rails.cache = ActiveSupport::Cache::MemoryStore.new
    example.run
  ensure
    Rails.cache = store
  end

  let(:headers) { {"Authorization" => auth_header} }

  def titles
    Nokogiri::XML(response.body).xpath("//atom:entry/atom:title", "atom" => "http://www.w3.org/2005/Atom").map(&:text)
  end

  before do
    create(:book, library: library, title: "First", file_path: "first.cbz")
    allow(Opds::FeedBuilder).to receive(:acquisition).and_call_original
  end

  it "builds a feed once while the catalog stays the same" do
    2.times { get "/opds/recent", headers: headers }

    expect(response).to have_http_status(:ok)
    expect(titles).to eq(["First"])
    expect(Opds::FeedBuilder).to have_received(:acquisition).once
  end

  it "builds the feed again once a book is added" do
    get "/opds/recent", headers: headers
    create(:book, library: library, title: "Second", file_path: "second.cbz")
    get "/opds/recent", headers: headers

    expect(titles).to contain_exactly("First", "Second")
  end

  it "builds the feed again once a book is edited" do
    get "/opds/recent", headers: headers
    travel 1.second do
      library.books.first.update!(title: "Renamed")
    end
    get "/opds/recent", headers: headers

    expect(titles).to eq(["Renamed"])
  end

  it "builds the feed again once the user's progress moves" do
    get "/opds/recent-reads", headers: headers
    expect(titles).to be_empty

    ReadingProgress.create!(user: user, book: library.books.first, current_page: 1, last_read_at: Time.current)
    get "/opds/recent-reads", headers: headers

    expect(titles).to eq(["First"])
  end

  it "keeps the feeds of each query apart" do
    get "/opds/libraries/#{library.id}", headers: headers
    get "/opds/libraries/#{library.id}", params: {tag_id: 0}, headers: headers

    expect(Opds::FeedBuilder).to have_received(:acquisition).twice
  end

  it "keeps each user's feeds apart" do
    get "/opds/recent", headers: headers
    other = create(:user)
    credentials = ActionController::HttpAuthentication::Basic.encode_credentials(other.email_address, "password123")
    get "/opds/recent", headers: {"Authorization" => credentials}

    expect(titles).to be_empty
  end

  it "answers that a feed has not changed without building it" do
    get "/opds/recent", headers: headers
    etag = response.headers["ETag"]
    get "/opds/recent", headers: headers.merge("If-None-Match" => etag)

    expect(response).to have_http_status(:not_modified)
    expect(Opds::FeedBuilder).to have_received(:acquisition).once
  end
end
