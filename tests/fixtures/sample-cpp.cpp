class SampleBase {
public:
    virtual ~SampleBase() {}
};

class SampleChild : public SampleBase {
public:
    int value() const { return 42; }
};
