#include <atomic>
#include <cerrno>
#include <chrono>
#include <cmath>
#include <cstddef>
#include <cstdint>
#include <cstdio>
#include <cstdlib>
#include <cstring>
#include <filesystem>
#include <map>
#include <mutex>
#include <string>
#include <string_view>
#include <sys/socket.h>
#include <sys/stat.h>
#include <sys/types.h>
#include <sys/un.h>
#include <thread>
#include <unistd.h>
#include <vector>

extern "C" {
int sharkshell_backend_visualizer(void* backend, const char* line, size_t len);
void sharkshell_backend_brightness_set(void* backend, double value, int has_value);
void sharkshell_backend_charge_set(void* backend, int64_t value, int has_value);
void sharkshell_backend_keyboard_set(void* backend, double value, int has_value);
void sharkshell_backend_keyboard_step(void* backend, int64_t delta, int has_delta);
void sharkshell_backend_route(void* backend, int route, const char* line, size_t len);
void sharkshell_backend_refresh(void* backend);
}

struct ParsedMessage {
	bool valid = false;
	bool object = false;
	bool has_op = false;
	std::string op;
	bool has_f64 = false;
	double f64 = 0.0;
	bool has_i64 = false;
	int64_t i64 = 0;
	bool has_delta_i64 = false;
	int64_t delta_i64 = 0;
};

struct NumberResult {
	double f64 = 0.0;
	bool i64_ok = false;
	int64_t i64 = 0;
};

class JsonParser {
public:
	JsonParser(const char* data, size_t size): data_(data), size_(size) {}

	bool parse(ParsedMessage& out) {
		skip_ws();
		if (pos_ >= size_) {
			return false;
		}
		if (data_[pos_] == '{') {
			out.object = true;
			if (!parse_object(true, &out, 0)) {
				return false;
			}
		} else {
			if (!parse_value(nullptr, 0)) {
				return false;
			}
		}
		skip_ws();
		if (pos_ != size_) {
			return false;
		}
		out.valid = true;
		return true;
	}

private:
	const char* data_;
	size_t size_;
	size_t pos_ = 0;

	void skip_ws() {
		while (pos_ < size_) {
			char c = data_[pos_];
			if (c == ' ' || c == '\t' || c == '\r' || c == '\n') {
				++pos_;
			} else {
				break;
			}
		}
	}

	static void append_utf8(std::string& out, uint32_t cp) {
		if (cp <= 0x7f) {
			out.push_back(static_cast<char>(cp));
		} else if (cp <= 0x7ff) {
			out.push_back(static_cast<char>(0xc0 | (cp >> 6)));
			out.push_back(static_cast<char>(0x80 | (cp & 0x3f)));
		} else if (cp <= 0xffff) {
			out.push_back(static_cast<char>(0xe0 | (cp >> 12)));
			out.push_back(static_cast<char>(0x80 | ((cp >> 6) & 0x3f)));
			out.push_back(static_cast<char>(0x80 | (cp & 0x3f)));
		} else {
			out.push_back(static_cast<char>(0xf0 | (cp >> 18)));
			out.push_back(static_cast<char>(0x80 | ((cp >> 12) & 0x3f)));
			out.push_back(static_cast<char>(0x80 | ((cp >> 6) & 0x3f)));
			out.push_back(static_cast<char>(0x80 | (cp & 0x3f)));
		}
	}

	bool parse_hex4(uint32_t& value) {
		if (pos_ + 4 > size_) {
			return false;
		}
		value = 0;
		for (int i = 0; i < 4; ++i) {
			char c = data_[pos_++];
			value <<= 4;
			if (c >= '0' && c <= '9') {
				value |= static_cast<uint32_t>(c - '0');
			} else if (c >= 'a' && c <= 'f') {
				value |= static_cast<uint32_t>(c - 'a' + 10);
			} else if (c >= 'A' && c <= 'F') {
				value |= static_cast<uint32_t>(c - 'A' + 10);
			} else {
				return false;
			}
		}
		return true;
	}

	bool parse_string(std::string& out) {
		if (pos_ >= size_ || data_[pos_] != '"') {
			return false;
		}
		++pos_;
		while (pos_ < size_) {
			unsigned char c = static_cast<unsigned char>(data_[pos_++]);
			if (c == '"') {
				return true;
			}
			if (c == '\\') {
				if (pos_ >= size_) {
					return false;
				}
				char esc = data_[pos_++];
				switch (esc) {
				case '"': out.push_back('"'); break;
				case '\\': out.push_back('\\'); break;
				case '/': out.push_back('/'); break;
				case 'b': out.push_back('\b'); break;
				case 'f': out.push_back('\f'); break;
				case 'n': out.push_back('\n'); break;
				case 'r': out.push_back('\r'); break;
				case 't': out.push_back('\t'); break;
				case 'u': {
					uint32_t cp = 0;
					if (!parse_hex4(cp)) {
						return false;
					}
					if (cp >= 0xd800 && cp <= 0xdbff) {
						if (pos_ + 2 > size_ || data_[pos_] != '\\' || data_[pos_ + 1] != 'u') {
							return false;
						}
						pos_ += 2;
						uint32_t low = 0;
						if (!parse_hex4(low) || low < 0xdc00 || low > 0xdfff) {
							return false;
						}
						cp = 0x10000 + ((cp - 0xd800) << 10) + (low - 0xdc00);
					} else if (cp >= 0xdc00 && cp <= 0xdfff) {
						return false;
					}
					append_utf8(out, cp);
					break;
				}
				default: return false;
				}
			} else if (c < 0x20) {
				return false;
			} else {
				out.push_back(static_cast<char>(c));
			}
		}
		return false;
	}

	bool parse_number(NumberResult& result) {
		size_t start = pos_;
		if (pos_ < size_ && data_[pos_] == '-') {
			++pos_;
		}
		if (pos_ >= size_) {
			return false;
		}
		if (data_[pos_] == '0') {
			++pos_;
			if (pos_ < size_ && data_[pos_] >= '0' && data_[pos_] <= '9') {
				return false;
			}
		} else if (data_[pos_] >= '1' && data_[pos_] <= '9') {
			while (pos_ < size_ && data_[pos_] >= '0' && data_[pos_] <= '9') {
				++pos_;
			}
		} else {
			return false;
		}
		bool has_frac = false;
		bool has_exp = false;
		if (pos_ < size_ && data_[pos_] == '.') {
			has_frac = true;
			++pos_;
			if (pos_ >= size_ || data_[pos_] < '0' || data_[pos_] > '9') {
				return false;
			}
			while (pos_ < size_ && data_[pos_] >= '0' && data_[pos_] <= '9') {
				++pos_;
			}
		}
		if (pos_ < size_ && (data_[pos_] == 'e' || data_[pos_] == 'E')) {
			has_exp = true;
			++pos_;
			if (pos_ < size_ && (data_[pos_] == '+' || data_[pos_] == '-')) {
				++pos_;
			}
			if (pos_ >= size_ || data_[pos_] < '0' || data_[pos_] > '9') {
				return false;
			}
			while (pos_ < size_ && data_[pos_] >= '0' && data_[pos_] <= '9') {
				++pos_;
			}
		}
		std::string token(data_ + start, pos_ - start);
		errno = 0;
		char* end = nullptr;
		result.f64 = std::strtod(token.c_str(), &end);
		if (end != token.c_str() + token.size() || !std::isfinite(result.f64)) {
			return false;
		}
		if (!has_frac && !has_exp) {
			errno = 0;
			end = nullptr;
			long long value = std::strtoll(token.c_str(), &end, 10);
			if (errno != ERANGE && end == token.c_str() + token.size()) {
				result.i64_ok = true;
				result.i64 = static_cast<int64_t>(value);
			}
		}
		return true;
	}

	bool parse_literal(const char* literal) {
		size_t length = std::strlen(literal);
		if (pos_ + length > size_ || std::memcmp(data_ + pos_, literal, length) != 0) {
			return false;
		}
		pos_ += length;
		return true;
	}

	bool parse_array(int depth) {
		if (depth > 128) {
			return false;
		}
		++pos_;
		skip_ws();
		if (pos_ < size_ && data_[pos_] == ']') {
			++pos_;
			return true;
		}
		for (;;) {
			skip_ws();
			if (!parse_value(nullptr, depth + 1)) {
				return false;
			}
			skip_ws();
			if (pos_ >= size_) {
				return false;
			}
			if (data_[pos_] == ',') {
				++pos_;
				continue;
			}
			if (data_[pos_] == ']') {
				++pos_;
				return true;
			}
			return false;
		}
	}

	bool parse_object(bool top, ParsedMessage* out, int depth) {
		if (depth > 128) {
			return false;
		}
		++pos_;
		skip_ws();
		if (pos_ < size_ && data_[pos_] == '}') {
			++pos_;
			return true;
		}
		for (;;) {
			skip_ws();
			if (pos_ >= size_ || data_[pos_] != '"') {
				return false;
			}
			std::string key;
			if (!parse_string(key)) {
				return false;
			}
			skip_ws();
			if (pos_ >= size_ || data_[pos_] != ':') {
				return false;
			}
			++pos_;
			skip_ws();
			if (top) {
				if (key == "op") {
					if (pos_ < size_ && data_[pos_] == '"') {
						std::string value;
						if (!parse_string(value)) {
							return false;
						}
						out->has_op = true;
						out->op = std::move(value);
					} else {
						if (!parse_value(nullptr, depth + 1)) {
							return false;
						}
						out->has_op = false;
						out->op.clear();
					}
				} else if (key == "value") {
					if (pos_ < size_ && (data_[pos_] == '-' || (data_[pos_] >= '0' && data_[pos_] <= '9'))) {
						NumberResult number;
						if (!parse_number(number)) {
							return false;
						}
						out->has_f64 = true;
						out->f64 = number.f64;
						out->has_i64 = number.i64_ok;
						out->i64 = number.i64;
					} else {
						if (!parse_value(nullptr, depth + 1)) {
							return false;
						}
						out->has_f64 = false;
						out->f64 = 0.0;
						out->has_i64 = false;
						out->i64 = 0;
					}
				} else if (key == "delta") {
					if (pos_ < size_ && (data_[pos_] == '-' || (data_[pos_] >= '0' && data_[pos_] <= '9'))) {
						NumberResult number;
						if (!parse_number(number)) {
							return false;
						}
						out->has_delta_i64 = number.i64_ok;
						out->delta_i64 = number.i64;
					} else {
						if (!parse_value(nullptr, depth + 1)) {
							return false;
						}
						out->has_delta_i64 = false;
						out->delta_i64 = 0;
					}
				} else {
					if (!parse_value(nullptr, depth + 1)) {
						return false;
					}
				}
			} else {
				if (!parse_value(nullptr, depth + 1)) {
					return false;
				}
			}
			skip_ws();
			if (pos_ >= size_) {
				return false;
			}
			if (data_[pos_] == ',') {
				++pos_;
				continue;
			}
			if (data_[pos_] == '}') {
				++pos_;
				return true;
			}
			return false;
		}
	}

	bool parse_value(ParsedMessage* out, int depth) {
		if (depth > 128 || pos_ >= size_) {
			return false;
		}
		char c = data_[pos_];
		if (c == '{') {
			return parse_object(false, out, depth);
		}
		if (c == '[') {
			return parse_array(depth);
		}
		if (c == '"') {
			std::string value;
			return parse_string(value);
		}
		if (c == '-' || (c >= '0' && c <= '9')) {
			NumberResult number;
			return parse_number(number);
		}
		if (c == 't') {
			return parse_literal("true");
		}
		if (c == 'f') {
			return parse_literal("false");
		}
		if (c == 'n') {
			return parse_literal("null");
		}
		return false;
	}
};

static std::string json_escape(const std::string& value) {
	std::string out;
	for (unsigned char c : value) {
		switch (c) {
		case '"': out += "\\\""; break;
		case '\\': out += "\\\\"; break;
		case '\b': out += "\\b"; break;
		case '\f': out += "\\f"; break;
		case '\n': out += "\\n"; break;
		case '\r': out += "\\r"; break;
		case '\t': out += "\\t"; break;
		default:
			if (c < 0x20) {
				char buf[8];
				std::snprintf(buf, sizeof(buf), "\\u%04x", static_cast<unsigned int>(c));
				out += buf;
			} else {
				out.push_back(static_cast<char>(c));
			}
		}
	}
	return out;
}

static std::string format_os_error(int err) {
	return std::string(std::strerror(err)) + " (os error " + std::to_string(err) + ")";
}

class LineReader {
public:
	explicit LineReader(int fd): fd_(fd) {}

	int read_line(std::string& out) {
		int total = 0;
		for (;;) {
			if (pos_ < len_) {
				char c = buf_[pos_++];
				out.push_back(c);
				++total;
				if (c == '\n') {
					return total;
				}
				continue;
			}
			ssize_t n = ::read(fd_, buf_, sizeof(buf_));
			if (n < 0) {
				if (errno == EINTR) {
					continue;
				}
				return -1;
			}
			if (n == 0) {
				return total;
			}
			pos_ = 0;
			len_ = static_cast<size_t>(n);
		}
	}

private:
	int fd_;
	char buf_[4096];
	size_t pos_ = 0;
	size_t len_ = 0;
};

class IpcServer {
public:
	IpcServer(int listener, std::string path): listener_(listener), path_(std::move(path)) {}

	void attach(void* backend) {
		backend_ = backend;
	}

	void run() {
		for (;;) {
			int fd = accept4(listener_, nullptr, nullptr, SOCK_CLOEXEC);
			if (fd < 0) {
				int err = errno;
				if (err == EINTR) {
					continue;
				}
				std::fprintf(stderr, "sharkshelld: accept failed: %s\n", format_os_error(err).c_str());
				std::this_thread::sleep_for(std::chrono::milliseconds(200));
				continue;
			}
			handle_client(fd);
		}
	}

	void broadcast(std::string_view line) {
		std::string data(line);
		data.push_back('\n');
		std::lock_guard<std::mutex> lock(clients_mu_);
		size_t write_index = 0;
		for (size_t index = 0; index < clients_.size(); ++index) {
			int fd = clients_[index];
			if (write_all(fd, data)) {
				clients_[write_index++] = fd;
			} else {
				::close(fd);
			}
		}
		clients_.resize(write_index);
	}

	void publish(const char* kind, const char* line, size_t len) {
		if (kind != nullptr) {
			std::string key(kind);
			if (key != "activity" && key != "niri" && key != "niri_status" && key != "snapshot") {
				std::lock_guard<std::mutex> lock(snapshots_mu_);
				snapshots_[std::move(key)] = std::string(line, len);
			}
		}
		broadcast(std::string_view(line, len));
	}

private:
	int listener_;
	std::string path_;
	void* backend_ = nullptr;
	std::mutex clients_mu_;
	std::vector<int> clients_;
	std::mutex snapshots_mu_;
	std::map<std::string, std::string> snapshots_;

	static bool write_all(int fd, const std::string& data) {
		size_t offset = 0;
		while (offset < data.size()) {
			ssize_t written = ::send(fd, data.data() + offset, data.size() - offset, MSG_NOSIGNAL);
			if (written < 0) {
				if (errno == EINTR) {
					continue;
				}
				return false;
			}
			if (written == 0) {
				return false;
			}
			offset += static_cast<size_t>(written);
		}
		return true;
	}

	void handle_client(int fd) {
		timeval timeout {};
		timeout.tv_sec = 0;
		timeout.tv_usec = 500000;
		setsockopt(fd, SOL_SOCKET, SO_SNDTIMEO, &timeout, sizeof(timeout));
		{
			std::lock_guard<std::mutex> lock(snapshots_mu_);
			std::string data;
			for (const auto& entry : snapshots_) {
				data.assign(entry.second);
				data.push_back('\n');
				write_all(fd, data);
			}
		}
		int reader = ::dup(fd);
		if (reader >= 0) {
			std::thread([this, reader]() {
				client_reader(reader);
			}).detach();
		}
		{
			std::lock_guard<std::mutex> lock(clients_mu_);
			clients_.push_back(fd);
		}
		if (backend_ != nullptr) {
			sharkshell_backend_refresh(backend_);
		}
	}

	void client_reader(int fd) {
		LineReader reader(fd);
		std::string line;
		for (;;) {
			line.clear();
			int result = reader.read_line(line);
			if (result <= 0) {
				break;
			}
			dispatch(line);
		}
		::close(fd);
	}

	void broadcast_error(const std::string& op) {
		std::string line = "{\"op\":\"" + json_escape(op) + "\",\"type\":\"error\"}";
		broadcast(line);
	}

	void dispatch(const std::string& line) {
		ParsedMessage message;
		JsonParser parser(line.data(), line.size());
		if (!parser.parse(message) || !message.object || !message.has_op || message.op.empty()) {
			return;
		}
		const std::string& op = message.op;
		if (op == "visualizer.toggleTopbar" || op == "visualizer.setTopbar"
		    || op == "visualizer.toggleFollowMusic" || op == "visualizer.setFollowMusic"
		    || op == "visualizer.refresh" || op == "visualizer.streamStart"
		    || op == "visualizer.streamStop") {
			if (sharkshell_backend_visualizer(backend_, line.data(), line.size()) != 0) {
				return;
			}
		}
		if (op == "brightness.set") {
			sharkshell_backend_brightness_set(
			    backend_, message.has_f64 ? message.f64 : 0.0, message.has_f64 ? 1 : 0
			);
			return;
		}
		if (op == "charge.set") {
			sharkshell_backend_charge_set(
			    backend_, message.has_i64 ? message.i64 : 0, message.has_i64 ? 1 : 0
			);
			return;
		}
		if (op == "keyboard_brightness.set") {
			sharkshell_backend_keyboard_set(
			    backend_, message.has_f64 ? message.f64 : 0.0, message.has_f64 ? 1 : 0
			);
			return;
		}
		if (op == "keyboard_brightness.step") {
			sharkshell_backend_keyboard_step(
			    backend_,
			    message.has_delta_i64 ? message.delta_i64 : 0,
			    message.has_delta_i64 ? 1 : 0
			);
			return;
		}
		int route = -1;
		if (op.rfind("idle.", 0) == 0) {
			route = 0;
		} else if (op.rfind("look.", 0) == 0 || op.rfind("theme.", 0) == 0
		           || op.rfind("transparency.", 0) == 0 || op.rfind("blur.", 0) == 0
		           || op.rfind("corner.", 0) == 0 || op.rfind("rgb.", 0) == 0
		           || op.rfind("apptheme.", 0) == 0) {
			route = 1;
		} else if (op.rfind("net.", 0) == 0) {
			route = 2;
		} else if (op.rfind("clipboard.", 0) == 0 || op.rfind("wallpaper.", 0) == 0) {
			route = 3;
		} else if (op.rfind("apps.", 0) == 0 || op.rfind("launcher.", 0) == 0) {
			route = 4;
		}
		if (route >= 0) {
			sharkshell_backend_route(backend_, route, line.data(), line.size());
			return;
		}
		broadcast_error(op);
	}
};

static std::atomic<IpcServer*> g_server {nullptr};

extern "C" void* sharkshell_ipc_server_new(const char* socket_path) {
	if (socket_path == nullptr) {
		return nullptr;
	}
	std::string path(socket_path);
	std::error_code ec;
	auto parent = std::filesystem::path(path).parent_path();
	if (!parent.empty()) {
		std::filesystem::create_directories(parent, ec);
	}
	struct stat st {};
	if (::stat(path.c_str(), &st) == 0) {
		int test = ::socket(AF_UNIX, SOCK_STREAM | SOCK_CLOEXEC, 0);
		bool alive = false;
		if (test >= 0) {
			sockaddr_un addr {};
			addr.sun_family = AF_UNIX;
			if (path.size() < sizeof(addr.sun_path)) {
				std::memcpy(addr.sun_path, path.c_str(), path.size() + 1);
				socklen_t length = static_cast<socklen_t>(
				    offsetof(sockaddr_un, sun_path) + path.size() + 1
				);
				if (::connect(test, reinterpret_cast<sockaddr*>(&addr), length) == 0) {
					alive = true;
				}
			}
			::close(test);
		}
		if (alive) {
			std::fprintf(stderr, "sharkshelld: already running at %s\n", path.c_str());
			return nullptr;
		}
		::unlink(path.c_str());
	}
	if (path.size() >= sizeof(sockaddr_un::sun_path)) {
		std::fprintf(
		    stderr, "sharkshelld: failed to bind %s: path must be shorter than SUN_LEN\n", path.c_str()
		);
		return nullptr;
	}
	int listener = ::socket(AF_UNIX, SOCK_STREAM | SOCK_CLOEXEC, 0);
	if (listener < 0) {
		int err = errno;
		std::fprintf(stderr, "sharkshelld: failed to bind %s: %s\n", path.c_str(), format_os_error(err).c_str());
		return nullptr;
	}
	sockaddr_un addr {};
	addr.sun_family = AF_UNIX;
	std::memcpy(addr.sun_path, path.c_str(), path.size() + 1);
	socklen_t length = static_cast<socklen_t>(offsetof(sockaddr_un, sun_path) + path.size() + 1);
	if (::bind(listener, reinterpret_cast<sockaddr*>(&addr), length) != 0) {
		int err = errno;
		::close(listener);
		std::fprintf(stderr, "sharkshelld: failed to bind %s: %s\n", path.c_str(), format_os_error(err).c_str());
		return nullptr;
	}
	::chmod(path.c_str(), 0600);
	if (::listen(listener, 128) != 0) {
		int err = errno;
		::close(listener);
		std::fprintf(stderr, "sharkshelld: failed to bind %s: %s\n", path.c_str(), format_os_error(err).c_str());
		return nullptr;
	}
	auto* server = new IpcServer(listener, path);
	g_server.store(server, std::memory_order_release);
	return server;
}

extern "C" void sharkshell_ipc_server_attach(void* server, void* backend) {
	if (server != nullptr) {
		static_cast<IpcServer*>(server)->attach(backend);
	}
}

extern "C" void sharkshell_ipc_server_run(void* server) {
	if (server != nullptr) {
		static_cast<IpcServer*>(server)->run();
	}
}

extern "C" void sharkshell_ipc_broadcast(const char* line, size_t len) {
	auto* server = g_server.load(std::memory_order_acquire);
	if (server != nullptr) {
		server->broadcast(std::string_view(line, len));
	}
}

extern "C" void sharkshell_ipc_publish(const char* kind, const char* line, size_t len) {
	auto* server = g_server.load(std::memory_order_acquire);
	if (server != nullptr) {
		server->publish(kind, line, len);
	}
}
