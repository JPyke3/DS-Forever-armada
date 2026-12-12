#include "catalogue.h"
#include "generator.h"

#include <iostream>
#include <limits>
#include <set>
#include <sys/resource.h>
#include <tuple>

namespace {
using namespace wc;

constexpr size_t maxFile = 32 << 20;
constexpr size_t maxBundle = 48 << 20;
constexpr double tile = 1600.0 / 3;
constexpr double origin = 32 * tile;
constexpr double radius = 28;

struct GameFiles {
    size_t count = 0;
    size_t bytes = 0;

    bool read(uint32_t fid, Bytes& out) {
        require(++count <= 512, "file count budget exceeded");
        std::cout << "read " << fid << std::endl;
        std::string line;
        require(static_cast<bool>(std::getline(std::cin, line)), "file server closed");
        if (line == "missing") return false;
        require(line.compare(0, 3, "ok ") == 0, "invalid file response");
        const size_t size = std::stoull(line.substr(3));
        require(size > 0 && size <= maxFile && size <= (192 << 20) - bytes, "file byte budget exceeded");
        bytes += size;
        out.resize(size);
        require(static_cast<bool>(std::cin.read(reinterpret_cast<char*>(out.data()), size)), "incomplete file");
        return true;
    }
};

bool city(uint32_t fid) {
    return fid == 7962574 || fid == 7801267 || fid == 7675285 || fid == 7964229;
}

Json units(const Root& root, uint32_t fid, int dset) {
    return city(fid) ? catalogueRooms(root, fid, dset, 120, 80) : catalogueUnits(root, fid, dset, 150);
}

bool bounded(const Json& unit) {
    const auto& b = unit["box"].arr();
    return !(unit.has("oversized") && unit["oversized"].boolean()) &&
           !(unit.has("degenerate_ownership") && unit["degenerate_ownership"].boolean()) &&
           b[1].num() > b[0].num() && b[3].num() > b[2].num() &&
           b[1].num() - b[0].num() <= 240 && b[3].num() - b[2].num() <= 240;
}

double distance(double x, double lo, double hi) {
    return std::max({lo - x, x - hi, 0.0});
}

std::vector<Placement> nearbyPlacements(Span bytes, V3 world) {
    const auto placed = modfPlacements(bytes);
    std::set<std::pair<uint32_t, uint32_t>> nearby;
    forEachChunk(bytes, [&](const std::string& tag, Span b) {
        if (tag != "MODF") return;
        for (size_t i = 0; i < b.n; i += 64) {
            // The MODF bounds use the same ADT axes as the position.
            const double x0 = b.f32(i + 32), x1 = b.f32(i + 44);
            const double z0 = b.f32(i + 40), z1 = b.f32(i + 52);
            const bool valid = x0 < x1 && z0 < z1;
            if (!valid || (distance(origin - world.y, x0, x1) <= radius &&
                           distance(origin - world.x, z0, z1) <= radius))
                nearby.emplace(b.u32(i), b.u32(i + 4));
        }
    });
    std::vector<Placement> out;
    for (const auto& p : placed)
        if (p.fid && p.scale >= 0.125 && p.scale <= 8 && nearby.count({p.fid, p.uniqueId})) out.push_back(p);
    return out;
}

Json discover(uint32_t wdt, V3 world, const FileReader& read) {
    Bytes terrain;
    require(read(wdt, terrain), "WDT unavailable");
    const auto chunks = chunkMap(Span(terrain));
    const Span header = chunks.get("MPHD");
    require(header.n >= 4, "missing WDT header");
    std::vector<Placement> placed;
    if (header.u32(0) & 1) {
        placed = nearbyPlacements(Span(terrain), world);
    } else {
        const Span main = chunks.get("MAIN"), maid = chunks.get("MAID");
        require(main.n == 4096 * 8 && maid.n == 4096 * 32, "missing WDT tile index");
        const int row = static_cast<int>(std::floor((origin - world.x) / tile));
        const int col = static_cast<int>(std::floor((origin - world.y) / tile));
        std::set<uint32_t> seen;
        for (int r = std::max(0, row - 1); r <= std::min(63, row + 1); ++r) {
            for (int c = std::max(0, col - 1); c <= std::min(63, col + 1); ++c) {
                const int entry = r * 64 + c;
                const auto fid = maid.u32(entry * 32 + 4);
                if (!(main.u32(entry * 8) & 1) || !fid || !seen.insert(fid).second) continue;
                Bytes data;
                if (!read(fid, data)) continue;
                try {
                    auto found = nearbyPlacements(Span(data), world);
                    placed.insert(placed.end(), found.begin(), found.end());
                } catch (const GeometryError&) {
                    // A malformed object tile cannot hide placements in neighboring tiles.
                }
            }
        }
    }
    auto proximity = [&](const Placement& p) { return std::hypot(p.origin.x - world.x, p.origin.y - world.y); };
    std::sort(placed.begin(), placed.end(), [&](const auto& a, const auto& b) {
        return std::make_tuple(!city(a.fid), proximity(a), a.fid, a.uniqueId) <
               std::make_tuple(!city(b.fid), proximity(b), b.fid, b.uniqueId);
    });
    std::set<std::pair<uint32_t, uint32_t>> seen;
    std::vector<std::tuple<double, double, std::string, uint32_t, Json>> candidates;
    std::map<std::pair<uint32_t, int>, Json> catalogues;
    for (const auto& p : placed) {
        if (!seen.emplace(p.fid, p.uniqueId).second) continue;
        if (seen.size() > 48) break;
        const auto local = p.toLocal(world);
        const auto key = std::make_pair(p.fid, p.dset);
        if (!catalogues.count(key)) {
            Bytes data;
            Json catalogue = Json::object();
            if (read(p.fid, data)) {
                try {
                    catalogue = units(wmoRoot(std::move(data)), p.fid, p.dset);
                } catch (const GeometryError&) {
                    // Placements without usable group metadata contribute no units.
                }
            }
            catalogues.emplace(key, std::move(catalogue));
        }
        const Json& catalogue = catalogues.at(key);
        for (const auto& name : catalogue.keys()) {
            const auto& unit = catalogue[name];
            if (!bounded(unit)) continue;
            const Json& box = unit["box"];
            const auto& b = box.arr();
            const double d = p.scale * std::hypot(distance(local.x, b[0].num(), b[1].num()),
                                                   distance(local.y, b[2].num(), b[3].num()));
            if (d > radius) continue;
            Json entry = Json::object();
            entry["key"] = name;
            entry["fid"] = p.fid;
            entry["uid"] = p.uniqueId;
            entry["dset"] = p.dset;
            entry["north"] = p.origin.x;
            entry["west"] = p.origin.y;
            entry["yaw"] = p.yaw;
            entry["scale"] = p.scale;
            entry["box"] = box;
            const double area = (b[1].num() - b[0].num()) * (b[3].num() - b[2].num()) * p.scale * p.scale;
            candidates.emplace_back(d, area, name, p.uniqueId, std::move(entry));
        }
    }
    std::sort(candidates.begin(), candidates.end(), [](const auto& a, const auto& b) {
        return std::tie(std::get<0>(a), std::get<1>(a), std::get<2>(a), std::get<3>(a)) <
               std::tie(std::get<0>(b), std::get<1>(b), std::get<2>(b), std::get<3>(b));
    });
    Json result = Json::array();
    for (size_t i = 0; i < std::min(size_t(24), candidates.size()); ++i)
        result.push(std::move(std::get<4>(candidates[i])));
    return result;
}

void word(Bytes& out, uint32_t value) {
    for (int shift = 0; shift < 32; shift += 8) out.push_back(static_cast<uint8_t>(value >> shift));
}

Bytes bake(uint32_t fid, int dset, const std::string& key, const FileReader& read) {
    Bytes data;
    require(read(fid, data), "WMO root unavailable");
    const auto root = wmoRoot(std::move(data));
    const auto catalogue = units(root, fid, dset);
    require(catalogue.has(key), "interior unit absent");
    const auto& unit = catalogue[key];
    require(bounded(unit), "interior unit exceeds work bounds");

    Spec spec;
    spec.key = key;
    spec.root = fid;
    spec.dset = dset;
    spec.dungeonFromGeometry = true;
    spec.profileId = city(fid) ? "city-room-r1" : "legacy-r1";
    spec.contextOnly = spec.clip = spec.portalOwnedRooms = city(fid);
    for (const Json& gi : unit["gis"].arr()) spec.seed.push_back(gi.integer());
    for (const Json& id : unit["group_fids"].arr()) spec.groupFids.push_back(id.integer());

    const std::set<int> seed(spec.seed.begin(), spec.seed.end());
    const auto selected = spec.clip ? seed : expandSelection(root, seed, spec.portalHops);
    std::array<double, 4> box{1e100, -1e100, 1e100, -1e100};
    for (const int gi : selected) {
        const auto& b = root.bounds.at(gi);
        box = {std::min(box[0], b[0]), std::max(box[1], b[3]), std::min(box[2], b[1]), std::max(box[3], b[4])};
    }
    require(box[1] - box[0] <= 240 && box[3] - box[2] <= 240, "expanded interior exceeds work bounds");

    auto result = generate(spec, std::to_string(fid), {}, [&](uint32_t id, Bytes& bytes) {
        if (id != fid) return read(id, bytes);
        bytes = root.data;
        return true;
    }, nullptr);
    auto& model = result.files.model;
    model["wmo"] = root.ch.get("MOHD").u32(32);
    model["art_groups"] = Json::object();
    for (const int gi : selected) {
        if (root.flags[gi] & 8) continue;
        Json bounds = Json::array();
        for (double v : root.bounds[gi]) bounds.push(v);
        model["art_groups"][std::to_string(gi)] = std::move(bounds);
    }
    const auto meta = model.dump();
    Bytes out;
    word(out, meta.size());
    out.insert(out.end(), meta.begin(), meta.end());
    for (const auto& [name, file] : result.files.files) {
        if (name == "models.json" || name == "places.json" || name == "interiors.json") continue;
        require(out.size() + 8 + name.size() + file.size() <= maxBundle, "interior output exceeds byte budget");
        word(out, name.size());
        word(out, file.size());
        out.insert(out.end(), name.begin(), name.end());
        out.insert(out.end(), file.begin(), file.end());
    }
    return out;
}

uint32_t fileId(const char* arg) {
    const auto id = std::stoull(arg);
    require(id > 0 && id <= std::numeric_limits<uint32_t>::max(), "invalid fileDataID");
    return static_cast<uint32_t>(id);
}

} // namespace

int main(int argc, char** argv) {
    const rlimit memory{1536ul << 20, 1536ul << 20};
    if (setrlimit(RLIMIT_AS, &memory) != 0) return 1;
    try {
        GameFiles game;
        const wc::FileReader read = [&](uint32_t fid, wc::Bytes& bytes) { return game.read(fid, bytes); };
        wc::Bytes payload;
        const std::string command = argc > 1 ? argv[1] : "";
        if (command == "discover" && argc == 5) {
            const double north = std::stod(argv[3]), west = std::stod(argv[4]);
            wc::require(std::isfinite(north) && std::isfinite(west) &&
                        std::max(std::abs(north), std::abs(west)) <= 100000, "invalid world position");
            const auto result = discover(fileId(argv[2]), {north, west, 0}, read).dump();
            payload.assign(result.begin(), result.end());
        } else if (command == "bake" && argc == 5) {
            const int dset = std::stoi(argv[3]);
            wc::require(dset >= 0 && dset <= 65535, "invalid doodad set");
            payload = bake(fileId(argv[2]), dset, argv[4], read);
        } else {
            wc::require(false, "expected discover WDT NORTH WEST or bake ROOT DOODAD_SET KEY");
        }
        std::cout << "done " << payload.size() << '\n';
        std::cout.write(reinterpret_cast<const char*>(payload.data()), payload.size());
        return std::cout ? 0 : 1;
    } catch (const std::exception& error) {
        std::cerr << error.what() << '\n';
        std::cout << "error\n";
        return 1;
    }
}
