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
    create(:book, library: library, title: "First", file_path: "first.cbz", page_count: 10)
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

  def last_read
    link = Nokogiri::XML(response.body).at_xpath("//pse:link", "pse" => "http://vaemendis.net/opds-pse/ns")
    link&.attribute_with_ns("lastRead", "http://vaemendis.net/opds-pse/ns")&.value
  end

  def read(book, page)
    progress = ReadingProgress.find_or_initialize_by(user: user, book: book)
    progress.update!(current_page: page, last_read_at: Time.current)
  end

  let(:separate) { headers.merge("X-Bookwall-Progress" => "separate") }

  it "serves the progress in the cached feed as it is now" do
    get "/opds/recent", headers: headers
    expect(last_read).to be_nil

    read(library.books.first, 4)
    get "/opds/recent", headers: headers

    expect(last_read).to eq("5")
    expect(Opds::FeedBuilder).to have_received(:acquisition).once
  end

  it "builds the books read most recently every time, as they follow the progress" do
    get "/opds/recent-reads", headers: headers
    expect(titles).to be_empty

    read(library.books.first, 1)
    get "/opds/recent-reads", headers: headers

    expect(titles).to eq(["First"])
  end

  describe "for clients that fetch the progress on its own" do
    it "leaves the progress out and answers 304 once it moves" do
      read(library.books.first, 2)
      get "/opds/recent", headers: separate
      expect(last_read).to be_nil
      expect(response.headers["Vary"]).to include("X-Bookwall-Progress")
      etag = response.headers["ETag"]

      read(library.books.first, 3)
      get "/opds/recent", headers: separate.merge("If-None-Match" => etag)

      expect(response).to have_http_status(:not_modified)
      expect(response.headers["Vary"]).to include("X-Bookwall-Progress")
    end

    it "gives the progress of the feed's books where the feed links" do
      get "/opds/recent", headers: separate
      href = Nokogiri::XML(response.body)
        .at_xpath("//atom:feed/atom:link[@rel='https://bookwall.joker1007.net/rel/progress']", "atom" => "http://www.w3.org/2005/Atom")["href"]
      expect(href).to eq("/opds/recent?view=progress")

      book = library.books.first
      read(book, 6)
      get href, headers: separate

      expect(response.parsed_body["progress"]).to contain_exactly(
        hash_including("book_id" => book.id, "current_page" => 6)
      )
    end

    it "gives the progress of only the books the feed's filters keep" do
      tag = create(:tag, name: "manga")
      tagged = create(:book, library: library, title: "Tagged", file_path: "tagged.cbz")
      tagged.tags << tag
      read(tagged, 1)
      read(library.books.find_by!(title: "First"), 2)

      get "/opds/libraries/#{library.id}", params: {tag_id: tag.id, view: "progress"}, headers: separate

      expect(response.parsed_body["progress"].pluck("book_id")).to eq([tagged.id])
    end

    it "answers 304 for a feed's progress while its books' progress holds" do
      tag = create(:tag, name: "manga")
      tagged = create(:book, library: library, title: "Tagged", file_path: "tagged.cbz")
      tagged.tags << tag
      read(tagged, 1)
      path = "/opds/libraries/#{library.id}?tag_id=#{tag.id}&view=progress"
      get path, headers: separate
      etag = response.headers["ETag"]

      read(library.books.find_by!(title: "First"), 2)
      get path, headers: separate.merge("If-None-Match" => etag)
      expect(response).to have_http_status(:not_modified)

      read(tagged, 3)
      get path, headers: separate.merge("If-None-Match" => etag)
      expect(response).to have_http_status(:ok)
      expect(response.parsed_body["progress"].pluck("current_page")).to eq([3])
    end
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
