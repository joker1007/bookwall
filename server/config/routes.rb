# frozen_string_literal: true

Rails.application.routes.draw do
  root to: redirect("/ui/")

  get "up" => "rails/health#show", as: :rails_health_check

  get "/ui", to: "spa#index"
  get "/ui/*unmatched", to: "spa#index"

  # Cover images are served via send_file so the fronting HTTP server
  # (Thruster) can take over the byte transfer with X-Sendfile and cache
  # the public responses, instead of streaming through Active Storage's
  # proxy controllers. Signed ids keep the URLs tamper-proof.
  scope :covers, format: false do
    get "blobs/:signed_id/*filename" => "covers#blob", as: :cover_blob
    get "thumbs/:signed_blob_id/:variation_key/*filename" => "covers#thumb", as: :cover_thumb
  end

  namespace :api do
    if ENV["BOOKWALL_E2E_RESET"] == "1"
      post "test_support/reset", to: "test_support#reset"
    end

    resource :session, only: %i[show create destroy]
    resources :registrations, only: %i[create]
    resource :registration_settings, only: %i[show update]
    resources :api_tokens, only: %i[index create destroy]
    resource :preferences, only: %i[show update]
    resource :scheduled_task_settings, only: %i[show update]
    resources :libraries do
      resources :scans, only: %i[create index]
    end
    resources :books do
      collection do
        post :bulk_favorite
        delete :bulk_favorite, action: :bulk_unfavorite
        post :bulk_destroy
        post :bulk_reload_metadata
        post :bulk_regenerate_cover
      end
      member do
        post :favorite
        delete :favorite, action: :unfavorite
        get :file
        get :next_in_series
        post :reload_metadata
        post :regenerate_cover
      end
      get "pages/:n", to: "pages#show", as: :page, constraints: {n: /\d+/}
      resource :progress, only: %i[show update], controller: "reading_progresses"
    end
    resources :series
    resources :authors
    resources :tags
    resources :collections do
      resources :books, only: %i[create destroy], controller: "collection_books"
    end
    resources :recent_reads, only: %i[index]
    resources :recent_favorites, only: %i[index]
    resources :users, only: %i[index]
    get "filesystem/browse", to: "filesystem#browse"
  end

  namespace :opds do
    root to: "feeds#root", as: :root
    get "/recent", to: "feeds#recent", as: :recent
    get "/recent-reads", to: "feeds#recent_reads", as: :recent_reads
    get "/favorites", to: "feeds#favorites", as: :favorites
    get "/libraries", to: "feeds#libraries", as: :libraries
    get "/libraries/:library_id", to: "feeds#library", as: :library
    get "/series", to: "feeds#series_index", as: :series_index
    get "/series/:series_id", to: "feeds#series_show", as: :series
    get "/authors", to: "feeds#authors_index", as: :authors_index
    get "/authors/:author_id", to: "feeds#author_show", as: :author
    get "/tags", to: "feeds#tags_index", as: :tags_index
    get "/tags/:tag_id", to: "feeds#tag_show", as: :tag
    get "/collections", to: "feeds#collections_index", as: :collections_index
    get "/collections/:collection_id", to: "feeds#collection_show", as: :collection
    post "/favorites", to: "favorites#create"
    post "/collections/:collection_id/books", to: "collection_books#create"
    # Include the format extension in the URL so OPDS readers that infer MIME
    # from the path (rather than the link's @type attribute) recognize the
    # downloaded book as EPUB/CBZ/PDF.
    get "/books/:book_id/file.:format",
      to: "downloads#file",
      as: :book_file,
      constraints: {format: /epub|cbz|pdf/}
    get "/books/:book_id/pages/:n", to: "pages#show", as: :book_page
    put "/books/:book_id/progress", to: "progress#update", as: :book_progress
    get "/books/:book_id/progress", to: "progress#show"
  end
end
