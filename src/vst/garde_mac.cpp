// Garde-fou autour des plugins, version Mac (voir garde.rs ; garde.c pour Windows).
//
// Un plantage arrive ici sous forme de signal. S'il survient pendant un appel gardé, sur ce même
// fil, l'exécution reprend à la sortie de l'appel ; sinon, il suit son cours normal.

#include <mach/mach.h>
#include <pthread.h>
#include <setjmp.h>
#include <signal.h>
#include <stdint.h>
#include <stdlib.h>
#include <string.h>
#include <sys/ucontext.h>

namespace {

// Mêmes codes que sous Windows, pour que Rack Live n'ait qu'une seule table.
const uint32_t MEMOIRE = 0xC0000005, DIVISION = 0xC0000094, PILE = 0xC00000FD;
const uint32_t INSTRUCTION = 0xC000001D, URGENCE = 0xC0000409, EXCEPTION_CPP = 0xE06D7363;

const int SIGNAUX[] = {SIGSEGV, SIGBUS, SIGFPE, SIGILL, SIGTRAP, SIGABRT};
const int NB = sizeof(SIGNAUX) / sizeof(SIGNAUX[0]);
const size_t SECOURS = 128 * 1024;

struct Appel {
    jmp_buf sortie;
    Appel *dessous;
    volatile uint32_t code;
    volatile uint64_t adresse;
};

/// Un par fil : l'appel gardé en cours, et une petite pile de secours pour les piles débordées.
struct Fil {
    Appel *appel;
    void *secours;
};

pthread_key_t CLE;
pthread_once_t UNE_FOIS = PTHREAD_ONCE_INIT;
struct sigaction AVANT[NB];
/// Appelée quand l'appli est perdue ; ne revient pas (absente pendant les essais et l'analyse).
void (*volatile FATAL)(uint32_t code, uint64_t adresse) = nullptr;

void fin_du_fil(void *p) {
    Fil *f = static_cast<Fil *>(p);
    if (f->secours) {
        stack_t s = {};
        s.ss_flags = SS_DISABLE;
        s.ss_size = SECOURS;
        sigaltstack(&s, nullptr);
        free(f->secours);
    }
    free(f);
}

/// Exécutée par le fil fautif, une fois le traitement du signal vraiment terminé.
[[noreturn]] void sortir(Appel *a) { _longjmp(a->sortie, 1); }

/// Fait reprendre le fil dans `sortir`. Sauter d'ici même laisserait macOS croire la pile de
/// secours encore prise : la prochaine pile débordée arrêterait alors toute l'appli (SIGILL).
void reprendre_a_la_sortie(ucontext_t *u, Appel *a) {
    // Sous l'appel gardé, tout ce que le plugin avait empilé est perdu : la place est libre.
    uint64_t sp = (reinterpret_cast<uint64_t>(a) - 4096) & ~uint64_t(15);
    auto &r = u->uc_mcontext->__ss;
#if defined(__arm64__)
    __darwin_arm_thread_state64_set_pc_fptr(r, sortir);
    __darwin_arm_thread_state64_set_sp(r, reinterpret_cast<void *>(sp));
    r.__x[0] = reinterpret_cast<uint64_t>(a);
#else
    r.__rip = reinterpret_cast<uint64_t>(sortir);
    r.__rsp = sp - 8; // comme juste après un appel
    r.__rdi = reinterpret_cast<uint64_t>(a);
#endif
}

uint32_t code_du(int sig, uint64_t vise, uint64_t sp) {
    uint64_t haut = reinterpret_cast<uint64_t>(pthread_get_stackaddr_np(pthread_self()));
    uint64_t bas = haut - pthread_get_stacksize_np(pthread_self());
    switch (sig) {
    case SIGFPE: return DIVISION;
    case SIGILL: return INSTRUCTION;
    case SIGTRAP:
    case SIGABRT: return URGENCE;
    // Pile débordée : l'adresse visée est juste sous la pile, et le fil y était arrivé.
    default: return (vise < bas + 65536 && sp < bas + 65536 && vise + (1 << 20) > bas) ? PILE : MEMOIRE;
    }
}

void signal_recu(int sig, siginfo_t *info, void *contexte) {
    Fil *f = static_cast<Fil *>(pthread_getspecific(CLE));
    ucontext_t *u = static_cast<ucontext_t *>(contexte);
#if defined(__arm64__)
    uint64_t pc = u->uc_mcontext->__ss.__pc, sp = u->uc_mcontext->__ss.__sp;
#else
    uint64_t pc = u->uc_mcontext->__ss.__rip, sp = u->uc_mcontext->__ss.__rsp;
#endif
    uint32_t code = code_du(sig, reinterpret_cast<uint64_t>(info->si_addr), sp);
    // Un arrêt demandé (`abort`) ne se rattrape pas : la mémoire est peut-être abîmée, et verrouillée.
    if (f && f->appel && sig != SIGABRT) {
        Appel *a = f->appel;
        a->code = code;
        a->adresse = pc;
        reprendre_a_la_sortie(u, a);
        return;
    }
    if (FATAL) FATAL(code, pc);
    // Pas pendant un appel gardé : on rend la main à qui s'en occupait avant nous.
    for (int i = 0; i < NB; i++) {
        if (SIGNAUX[i] != sig) continue;
        if ((AVANT[i].sa_flags & SA_SIGINFO) && AVANT[i].sa_sigaction) {
            AVANT[i].sa_sigaction(sig, info, contexte);
        } else {
            signal(sig, SIG_DFL); // l'instruction fautive est rejouée, et l'appli s'arrête
        }
    }
}

void poser() {
    for (int i = 0; i < NB; i++) {
        if (SIGNAUX[i] == SIGABRT && !FATAL) continue;
        struct sigaction a, avant;
        memset(&a, 0, sizeof a);
        a.sa_sigaction = signal_recu;
        a.sa_flags = SA_SIGINFO | SA_ONSTACK;
        sigemptyset(&a.sa_mask);
        if (sigaction(SIGNAUX[i], &a, &avant) == 0 && avant.sa_sigaction != signal_recu) AVANT[i] = avant;
    }
}

void preparer() {
    pthread_key_create(&CLE, fin_du_fil);
    poser();
}

Fil *ce_fil() {
    pthread_once(&UNE_FOIS, preparer);
    Fil *f = static_cast<Fil *>(pthread_getspecific(CLE));
    if (f) return f;
    f = static_cast<Fil *>(calloc(1, sizeof(Fil)));
    if (!f) return nullptr;
    stack_t s = {};
    if (sigaltstack(nullptr, &s) == 0 && (s.ss_flags & SS_DISABLE)) {
        f->secours = malloc(SECOURS);
        if (f->secours) {
            s.ss_sp = f->secours;
            s.ss_size = SECOURS;
            s.ss_flags = 0;
            sigaltstack(&s, nullptr);
        }
    }
    pthread_setspecific(CLE, f);
    return f;
}

} // namespace

/// À rappeler après chaque chargement de plugin : certains posent leurs propres signaux.
extern "C" void grl_garde_poser() {
    pthread_once(&UNE_FOIS, preparer);
    poser();
}

extern "C" void grl_garde_fatal(void (*f)(uint32_t, uint64_t)) {
    FATAL = f;
    grl_garde_poser();
}

/// Appelle `f(ctx)`. Rend 1 si tout va bien, 0 si l'appel a planté (code et adresse remplis).
extern "C" int32_t grl_garde(void (*f)(void *), void *ctx, uint32_t *code, uint64_t *adresse) {
    Fil *fil = ce_fil();
    if (!fil) {
        f(ctx);
        return 1;
    }
    Appel a;
    a.dessous = fil->appel;
    a.code = 0;
    a.adresse = 0;
    volatile int32_t bien = 0;
    if (_setjmp(a.sortie) == 0) {
        fil->appel = &a;
        try {
            f(ctx);
            bien = 1;
        } catch (...) {
            a.code = EXCEPTION_CPP;
        }
    }
    fil->appel = a.dessous;
    *code = a.code;
    *adresse = a.adresse;
    return bien;
}
