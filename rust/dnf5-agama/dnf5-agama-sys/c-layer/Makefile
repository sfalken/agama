AR=ar
CXX=g++
CXXFLAGS=-Wall -I./include -I./internal -std=c++20 -fPIE $(shell pkg-config --cflags libdnf5)
DEPS = include/lib.h include/callbacks.h internal/callbacks.hxx
OBJ = lib.o

all: libagama-dnf5.a

clean:
	rm -vf *.o *.a

check:
	git ls-files | grep -E '\.(c|h|cxx|hxx)$$' | \
	  xargs --verbose clang-format --style=llvm -Werror --dry-run

libagama-dnf5.a: $(OBJ)
	$(AR) -crs $@ $^

%.o: %.cxx $(DEPS)
	$(CXX) -c -o $@ $< $(CXXFLAGS)

format:
	git ls-files | grep -E '\.(c|h|cxx|hxx)$$' | \
	  xargs --verbose clang-format --style=llvm -i
