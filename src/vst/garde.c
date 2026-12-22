/* Garde-fou autour des appels aux plugins (Windows).
 *
 * Un plugin est du code étranger : s'il plante (accès mémoire interdit, division par zéro,
 * exception C++ oubliée…), Windows arrête tout le programme. Ce petit morceau de C attrape
 * le plantage à la sortie du plugin, ce que Rust ne sait pas faire. Rust note le fautif et
 * ne l'appelle plus jamais (voir garde.rs). */
#include <malloc.h>
#include <stdint.h>
#include <windows.h>

static int note(EXCEPTION_POINTERS *e, uint32_t *code, uint64_t *addr) {
    *code = e->ExceptionRecord->ExceptionCode;
    *addr = (uint64_t)(uintptr_t)e->ExceptionRecord->ExceptionAddress;
    return EXCEPTION_EXECUTE_HANDLER;
}

/* Renvoie 1 si `f` s'est terminée, 0 si elle a planté. */
int grl_garde(void (*f)(void *), void *ctx, uint32_t *code, uint64_t *addr) {
    __try {
        f(ctx);
        return 1;
    } __except (note(GetExceptionInformation(), code, addr)) {
        if (*code == EXCEPTION_STACK_OVERFLOW) {
            _resetstkoflw();
        }
        return 0;
    }
}
