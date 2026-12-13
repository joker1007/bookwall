# frozen_string_literal: true

module Opds
  class BaseController < ActionController::API
    include ActionController::HttpAuthentication::Basic::ControllerMethods
    include LibraryScoping

    before_action :authenticate_opds_user!

    private

    def authenticate_opds_user!
      bearer_user || basic_user || render_unauthorized
    end

    def bearer_user
      header = request.headers["Authorization"].to_s
      return nil unless header.start_with?("Bearer ")
      token = header.sub(/\ABearer\s+/, "")
      api_token = ApiToken.authenticate(token)
      return nil unless api_token
      Current.api_token = api_token
      api_token.user
    end

    def basic_user
      authenticate_with_http_basic do |email, password|
        user = User.authenticate_by(email_address: email, password: password)
        Current.session = user.sessions.create!(user_agent: request.user_agent, ip_address: request.remote_ip) if user
        user
      end
    end

    def render_unauthorized
      response.set_header("WWW-Authenticate", 'Basic realm="Bookwall OPDS"')
      render plain: "Unauthorized", status: :unauthorized
    end

    # Bookwall's own clients send it to have feeds without the progress, which
    # they fetch on its own: such a feed changes only with the catalog.
    PROGRESS_HEADER = "X-Bookwall-Progress"

    def render_feed(xml, book_ids: [])
      render_built(xml, Opds::ACQUISITION_MIME, book_ids)
    end

    def render_navigation(xml)
      render_built(xml, Opds::NAVIGATION_MIME, [])
    end

    # Serves the feed asked for from the cache while the catalog it was built
    # from stays the same; otherwise the action builds it and it is kept.
    def serve_cached_feed
      version = Opds::CatalogVersion.for(Current.user, library_ids: accessible_library_ids)
      query = request.query_parameters.except("view").sort
      @feed_cache_key = ["opds", Current.user.id, request.path, query, version]
      vary_on_progress
      return if separate_progress? && !stale?(etag: @feed_cache_key)

      cached = Rails.cache.read(@feed_cache_key)
      serve_feed(cached) if cached
    end

    def render_built(xml, content_type, book_ids)
      feed = {xml: xml, content_type: content_type, book_ids: book_ids}
      Rails.cache.write(@feed_cache_key, feed) if @feed_cache_key
      serve_feed(feed)
    end

    def serve_feed(feed)
      vary_on_progress
      if params[:view] == "progress"
        progress = {progress: Opds::Progress.of_books(feed[:book_ids], Current.user)}
        render json: progress if stale?(etag: progress)
      elsif separate_progress?
        xml = Opds::Progress.strip(feed[:xml])
        # A cached feed was told fresh or stale by its cache key already.
        send_xml(xml, feed[:content_type]) if @feed_cache_key || stale?(etag: xml)
      else
        xml = Opds::Progress.fill(feed[:xml], Current.user)
        send_xml(xml, feed[:content_type]) if stale?(etag: xml)
      end
    end

    def vary_on_progress
      response.set_header("Vary", "Accept-Encoding, #{PROGRESS_HEADER}")
    end

    def separate_progress?
      request.headers[PROGRESS_HEADER] == "separate" && params[:view] != "progress"
    end

    def send_xml(xml, content_type)
      encoding, body = Opds::Compression.encode(xml, request.get_header("HTTP_ACCEPT_ENCODING"))
      if encoding
        response.set_header("Content-Encoding", encoding)
        render body: body, content_type: content_type
      else
        render plain: xml, content_type: content_type
      end
    end
  end
end
